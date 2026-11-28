use std::{
    env, fs,
    fs::OpenOptions,
    io::{self, Read, Write},
    os::unix::fs::OpenOptionsExt,
    path::{Path, PathBuf},
    process::Stdio,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use anyhow::{bail, Context, Result};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine as _};
use reqwest::{Client, StatusCode, Url};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
    process::Command,
    time::{sleep, timeout, Instant},
};

const APP_DIRECTORY: &str = "tplayer";
const LEGACY_APP_DIRECTORY: &str = "soundcloud-tui";
const TOKEN_FILE: &str = "oauth.json";
const CREDENTIALS_FILE: &str = "credentials.json";
const DEFAULT_REDIRECT_URI: &str = "http://127.0.0.1:17384/callback";
const AUTHORIZE_URL: &str = "https://secure.soundcloud.com/authorize";
const TOKEN_URL: &str = "https://secure.soundcloud.com/oauth/token";
const APP_REGISTRATION_API: &str = "https://api-reg.soundcloud.com";
const PAIRING_ACTIVATE_URL: &str = "https://secure.soundcloud.com/activate";

// Public client used by SoundCloud's official API registration CLI. It can only
// authorize the app-registration flow and is not a Tplayer application secret.
const SOUNDCLOUD_API_CLI_CLIENT_ID: &str = "nXIZT4VQQYkgHs75vpIYbnINQciCkV5Y";

pub struct AuthSession {
    pub access_token: String,
}

struct StoredToken {
    access_token: String,
    refresh_token: Option<String>,
    expires_at: u64,
}

#[derive(Clone)]
struct AppCredentials {
    client_id: String,
    client_secret: String,
    redirect_uri: String,
    credentials_urn: Option<String>,
    name: Option<String>,
}

pub fn is_auth_command(arguments: &[String]) -> bool {
    matches!(
        arguments.get(1).map(String::as_str),
        Some("auth" | "login" | "status" | "logout")
    )
}

pub async fn run_command(arguments: &[String]) -> Result<()> {
    let command = match arguments.get(1).map(String::as_str) {
        Some("auth") => arguments.get(2).map(String::as_str),
        command => command,
    };
    match command {
        Some("login") => login().await,
        Some("status") => status().await,
        Some("logout") => logout().await,
        _ => {
            println!("Tplayer account commands:");
            println!("  tp login    — войти через браузер");
            println!("  tp status   — проверить аккаунт");
            println!("  tp logout   — отключить аккаунт");
            Ok(())
        }
    }
}

pub async fn load_session(http: &Client) -> Result<Option<AuthSession>> {
    if let Some(access_token) = first_env(&["TPLAYER_ACCESS_TOKEN", "SOUNDCLOUD_TUI_ACCESS_TOKEN"])
    {
        return Ok(Some(AuthSession { access_token }));
    }

    let path = token_path()?;
    let Some(mut token) = read_token_with_migration(&path)? else {
        return Ok(None);
    };
    if token.expires_at > unix_time().saturating_add(60) {
        return Ok(Some(AuthSession {
            access_token: token.access_token,
        }));
    }

    let refresh_token = token
        .refresh_token
        .take()
        .context("Сессия SoundCloud истекла и не содержит refresh token")?;
    let credentials = load_credentials()?.context("Сессия истекла. Выполните `tp login`")?;
    let value = http
        .post(TOKEN_URL)
        .header("accept", "application/json; charset=utf-8")
        .form(&[
            ("grant_type", "refresh_token"),
            ("client_id", credentials.client_id.as_str()),
            ("client_secret", credentials.client_secret.as_str()),
            ("refresh_token", refresh_token.as_str()),
        ])
        .send()
        .await
        .context("Не удалось обновить сессию SoundCloud")?
        .error_for_status()
        .context("SoundCloud отклонил обновление сессии")?
        .json::<Value>()
        .await
        .context("Не удалось разобрать новую сессию SoundCloud")?;
    let token = token_from_response(&value)?;
    write_token(&path, &token)?;
    Ok(Some(AuthSession {
        access_token: token.access_token,
    }))
}

async fn login() -> Result<()> {
    let http = http_client()?;
    let credentials = match load_credentials()? {
        Some(credentials) => credentials,
        None => provision_credentials(&http).await?,
    };
    let token = browser_oauth_login(&http, &credentials).await?;
    write_token(&token_path()?, &token)?;
    println!("Аккаунт SoundCloud подключён. Запустите `tp`.");
    Ok(())
}

async fn provision_credentials(http: &Client) -> Result<AppCredentials> {
    println!("Tplayer впервые подключается к SoundCloud.");
    println!("Сейчас откроется официальный браузерный вход SoundCloud.");
    println!("Для создания API-приложения SoundCloud может потребовать Artist Pro.\n");

    let registration_token = remote_pairing_login(http).await?;
    let (app, created) = create_or_find_app(http, &registration_token).await?;
    let mut credentials = credentials_from_app(&app)
        .context("SoundCloud не вернул Client ID/Secret для приложения")?;

    if credentials.redirect_uri != DEFAULT_REDIRECT_URI {
        if !created
            && credentials.name.as_deref() != Some("Tplayer")
            && !confirm_redirect_change(credentials.name.as_deref())?
        {
            bail!("Вход отменён: redirect URI существующего приложения не изменён");
        }
        update_redirect_uri(http, &registration_token, &credentials).await?;
        credentials.redirect_uri = DEFAULT_REDIRECT_URI.to_owned();
    }

    write_credentials(&credentials_path()?, &credentials)?;
    println!("API-приложение Tplayer настроено локально.\n");
    Ok(credentials)
}

async fn remote_pairing_login(http: &Client) -> Result<String> {
    let pairing: Value = http
        .post(format!("{APP_REGISTRATION_API}/pairing/codes"))
        .query(&[("client_id", SOUNDCLOUD_API_CLI_CLIENT_ID)])
        .json(&json!({
            "device": {
                "id": random_uuid()?,
                "type": "cli",
                "name": "Tplayer"
            }
        }))
        .send()
        .await
        .context("Не удалось начать браузерный вход SoundCloud")?
        .error_for_status()
        .context("SoundCloud не разрешил браузерный вход")?
        .json()
        .await
        .context("Некорректный ответ браузерного входа SoundCloud")?;
    let code = pairing
        .get("code")
        .and_then(Value::as_str)
        .context("SoundCloud не вернул pairing code")?
        .to_owned();
    let poll_token = pairing
        .get("poll_token")
        .and_then(Value::as_str)
        .context("SoundCloud не вернул pairing poll token")?
        .to_owned();
    let interval = pairing
        .get("poll_interval_seconds")
        .and_then(Value::as_u64)
        .unwrap_or(3)
        .max(1);
    let activate_url = format!("{PAIRING_ACTIVATE_URL}/{code}");
    println!("Подтвердите вход в браузере:");
    println!("{activate_url}\n");
    open_browser(&activate_url).await;

    let deadline = Instant::now() + Duration::from_secs(10 * 60);
    while Instant::now() < deadline {
        sleep(Duration::from_secs(interval)).await;
        let response = http
            .get(format!("{APP_REGISTRATION_API}/pairing/codes/{code}"))
            .query(&[
                ("client_id", SOUNDCLOUD_API_CLI_CLIENT_ID),
                ("poll_token", poll_token.as_str()),
            ])
            .send()
            .await
            .context("Не удалось проверить подтверждение входа")?;
        if matches!(
            response.status(),
            StatusCode::NOT_FOUND | StatusCode::GATEWAY_TIMEOUT
        ) {
            continue;
        }
        let response = response
            .error_for_status()
            .context("SoundCloud отклонил подтверждение входа")?;
        let status: Value = response.json().await?;
        if status.get("status").and_then(Value::as_str) == Some("expired") {
            bail!("Код входа истёк. Повторите `tp login`");
        }
        if status.get("status").and_then(Value::as_str) != Some("activated") {
            continue;
        }

        let response = http
            .post(format!("{APP_REGISTRATION_API}/pairing/sign-in"))
            .query(&[("client_id", SOUNDCLOUD_API_CLI_CLIENT_ID)])
            .json(&json!({
                "client_id": SOUNDCLOUD_API_CLI_CLIENT_ID,
                "pairing_code": code,
                "poll_token": poll_token,
                "scope": ""
            }))
            .send()
            .await
            .context("Не удалось завершить браузерный вход")?
            .error_for_status()
            .context("SoundCloud не завершил браузерный вход")?;
        let value: Value = response.json().await?;
        return value
            .pointer("/session/access_token")
            .or_else(|| value.get("access_token"))
            .and_then(Value::as_str)
            .map(str::to_owned)
            .context("SoundCloud не вернул временный access token");
    }
    bail!("Время ожидания браузерного входа истекло")
}

async fn create_or_find_app(http: &Client, access_token: &str) -> Result<(Value, bool)> {
    let website =
        first_env(&["TPLAYER_APP_WEBSITE"]).unwrap_or_else(|| "http://127.0.0.1:17384/".to_owned());
    let response = http
        .post(format!("{APP_REGISTRATION_API}/me/apps"))
        .header("Authorization", format!("OAuth {access_token}"))
        .json(&json!({
            "name": "Tplayer",
            "description": "Local terminal SoundCloud music player",
            "website": website
        }))
        .send()
        .await
        .context("Не удалось зарегистрировать Tplayer в SoundCloud")?;
    let status = response.status();
    let text = response.text().await?;
    if status == StatusCode::CREATED {
        return Ok((serde_json::from_str(&text)?, true));
    }
    let error_code = structured_error_code(&text);
    if status == StatusCode::FORBIDDEN
        && error_code.as_deref() == Some("user_already_has_application")
    {
        let page: Value = http
            .get(format!("{APP_REGISTRATION_API}/me/apps"))
            .header("Authorization", format!("OAuth {access_token}"))
            .send()
            .await?
            .error_for_status()?
            .json()
            .await?;
        let apps = page
            .get("collection")
            .and_then(Value::as_array)
            .context("SoundCloud не вернул список API-приложений")?;
        let app = apps
            .iter()
            .find(|app| app.get("name").and_then(Value::as_str) == Some("Tplayer"))
            .or_else(|| (apps.len() == 1).then(|| &apps[0]))
            .context("Найдено несколько API-приложений, но среди них нет Tplayer")?;
        return Ok((app.clone(), false));
    }
    if status == StatusCode::FORBIDDEN
        && error_code.as_deref() == Some("application_creation_not_available")
    {
        bail!("SoundCloud не разрешил создать API-приложение. Для этого требуется Artist Pro")
    }
    if error_code.as_deref() == Some("application_website_not_allowed") {
        bail!(
            "SoundCloud не принял адрес приложения. Задайте корректный TPLAYER_APP_WEBSITE и повторите `tp login`"
        )
    }
    bail!(
        "SoundCloud не создал API-приложение ({}): {}",
        status,
        error_detail(&text)
    )
}

async fn update_redirect_uri(
    http: &Client,
    access_token: &str,
    credentials: &AppCredentials,
) -> Result<()> {
    let urn = credentials
        .credentials_urn
        .as_deref()
        .context("SoundCloud не вернул URN учётных данных приложения")?;
    let mut url = Url::parse(&format!("{APP_REGISTRATION_API}/me/apps/"))?;
    url.path_segments_mut()
        .map_err(|_| anyhow::anyhow!("Некорректный адрес регистрации SoundCloud"))?
        .push(urn);
    let response = http
        .put(url)
        .header("Authorization", format!("OAuth {access_token}"))
        .json(&json!({ "redirect_uri": DEFAULT_REDIRECT_URI }))
        .send()
        .await
        .context("Не удалось настроить redirect URI")?;
    let status = response.status();
    let text = response.text().await?;
    if !status.is_success() {
        bail!(
            "SoundCloud не принял redirect URI ({}): {}",
            status,
            error_detail(&text)
        );
    }
    Ok(())
}

async fn browser_oauth_login(http: &Client, credentials: &AppCredentials) -> Result<StoredToken> {
    let redirect = Url::parse(&credentials.redirect_uri).context("Некорректный redirect URI")?;
    let host = redirect.host_str().unwrap_or_default();
    if redirect.scheme() != "http" || !matches!(host, "127.0.0.1" | "localhost") {
        bail!(
            "Для автоматического входа нужен локальный redirect URI. Выполните `tp login` после настройки {}",
            DEFAULT_REDIRECT_URI
        );
    }
    let port = redirect
        .port_or_known_default()
        .context("В redirect URI не указан порт")?;
    let listener = TcpListener::bind(("127.0.0.1", port))
        .await
        .with_context(|| format!("Не удалось открыть локальный callback-порт {port}"))?;
    let verifier = random_urlsafe(48)?;
    let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));
    let state = random_urlsafe(24)?;
    let mut authorize = Url::parse(AUTHORIZE_URL)?;
    authorize
        .query_pairs_mut()
        .append_pair("client_id", &credentials.client_id)
        .append_pair("redirect_uri", &credentials.redirect_uri)
        .append_pair("response_type", "code")
        .append_pair("code_challenge", &challenge)
        .append_pair("code_challenge_method", "S256")
        .append_pair("state", &state);

    println!("Войдите в SoundCloud в открывшемся браузере:");
    println!("{authorize}\n");
    open_browser(authorize.as_str()).await;
    let callback = wait_for_callback(listener, &redirect).await?;
    if let Some(error) = query_value(&callback, "error") {
        let description = query_value(&callback, "error_description").unwrap_or(error);
        bail!("SoundCloud отменил вход: {description}");
    }
    let returned_state = query_value(&callback, "state").context("SoundCloud не вернул state")?;
    if returned_state != state {
        bail!("Проверка OAuth state не пройдена; вход отменён");
    }
    let code = query_value(&callback, "code").context("SoundCloud не вернул код авторизации")?;

    let value = http
        .post(TOKEN_URL)
        .header("accept", "application/json; charset=utf-8")
        .form(&[
            ("grant_type", "authorization_code"),
            ("client_id", credentials.client_id.as_str()),
            ("client_secret", credentials.client_secret.as_str()),
            ("redirect_uri", credentials.redirect_uri.as_str()),
            ("code_verifier", verifier.as_str()),
            ("code", code.as_str()),
        ])
        .send()
        .await
        .context("Не удалось отправить код авторизации")?
        .error_for_status()
        .context("SoundCloud отклонил код авторизации")?
        .json::<Value>()
        .await
        .context("Не удалось разобрать ответ авторизации")?;
    token_from_response(&value)
}

async fn wait_for_callback(listener: TcpListener, redirect: &Url) -> Result<Url> {
    let expected_path = redirect.path().to_owned();
    let host = redirect.host_str().unwrap_or("127.0.0.1").to_owned();
    let port = redirect.port_or_known_default().unwrap_or(80);
    timeout(Duration::from_secs(10 * 60), async move {
        loop {
            let (mut stream, _) = listener.accept().await?;
            let mut request = vec![0_u8; 16 * 1024];
            let read = stream.read(&mut request).await?;
            let request = String::from_utf8_lossy(&request[..read]);
            let target = request
                .lines()
                .next()
                .and_then(|line| line.split_whitespace().nth(1))
                .unwrap_or("/");
            let callback = Url::parse(&format!("http://{host}:{port}{target}"))?;
            if callback.path() != expected_path {
                send_browser_response(&mut stream, 404, "Tplayer: страница не найдена").await?;
                continue;
            }
            send_browser_response(
                &mut stream,
                200,
                "Tplayer подключён к SoundCloud. Можно закрыть вкладку и вернуться в терминал.",
            )
            .await?;
            return Ok(callback);
        }
    })
    .await
    .context("Время ожидания входа через браузер истекло")?
}

async fn send_browser_response(
    stream: &mut tokio::net::TcpStream,
    status: u16,
    message: &str,
) -> Result<()> {
    let body = format!(
        "<!doctype html><meta charset=\"utf-8\"><title>Tplayer</title>\
         <style>body{{font:18px system-ui;max-width:42rem;margin:5rem auto;padding:1rem}}</style>\
         <h1>Tplayer</h1><p>{message}</p>"
    );
    let reason = if status == 200 { "OK" } else { "Not Found" };
    let response = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: text/html; charset=utf-8\r\n\
         Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    stream.write_all(response.as_bytes()).await?;
    stream.shutdown().await?;
    Ok(())
}

async fn status() -> Result<()> {
    let http = http_client()?;
    let Some(session) = load_session(&http).await? else {
        println!("Аккаунт SoundCloud не подключён. Выполните `tp login`.");
        return Ok(());
    };
    let profile = http
        .get("https://api.soundcloud.com/me")
        .header("Authorization", format!("OAuth {}", session.access_token))
        .send()
        .await
        .context("SoundCloud не ответил")?
        .error_for_status()
        .context("Сессия SoundCloud недействительна")?
        .json::<Value>()
        .await?;
    let username = profile
        .get("username")
        .and_then(Value::as_str)
        .unwrap_or("неизвестный пользователь");
    let plan = profile
        .get("plan")
        .and_then(Value::as_str)
        .unwrap_or("unknown");
    println!("SoundCloud подключён: {username} ({plan})");
    Ok(())
}

async fn logout() -> Result<()> {
    let http = http_client()?;
    if let Some(session) = load_session(&http).await? {
        http.post("https://api.soundcloud.com/disconnect")
            .header("Authorization", format!("OAuth {}", session.access_token))
            .send()
            .await
            .context("Не удалось отключить приложение от SoundCloud")?
            .error_for_status()
            .context("SoundCloud не отключил приложение")?;
    }
    remove_if_exists(&token_path()?)?;
    println!("Аккаунт SoundCloud отключён.");
    Ok(())
}

fn load_credentials() -> Result<Option<AppCredentials>> {
    let client_id = first_env(&["TPLAYER_CLIENT_ID", "SOUNDCLOUD_TUI_CLIENT_ID"]);
    let client_secret = first_env(&["TPLAYER_CLIENT_SECRET", "SOUNDCLOUD_TUI_CLIENT_SECRET"]);
    if client_id.is_some() || client_secret.is_some() {
        return Ok(Some(AppCredentials {
            client_id: client_id
                .context("Задан Client Secret, но отсутствует TPLAYER_CLIENT_ID")?,
            client_secret: client_secret
                .context("Задан Client ID, но отсутствует TPLAYER_CLIENT_SECRET")?,
            redirect_uri: first_env(&["TPLAYER_REDIRECT_URI", "SOUNDCLOUD_TUI_REDIRECT_URI"])
                .unwrap_or_else(|| DEFAULT_REDIRECT_URI.to_owned()),
            credentials_urn: None,
            name: Some("Tplayer".to_owned()),
        }));
    }
    read_credentials(&credentials_path()?)
}

fn credentials_from_app(value: &Value) -> Option<AppCredentials> {
    Some(AppCredentials {
        client_id: value.get("client_id")?.as_str()?.to_owned(),
        client_secret: value.get("client_secret")?.as_str()?.to_owned(),
        redirect_uri: value
            .get("redirect_uri")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned(),
        credentials_urn: value
            .get("credentials")
            .and_then(Value::as_str)
            .map(str::to_owned),
        name: value.get("name").and_then(Value::as_str).map(str::to_owned),
    })
}

fn read_credentials(path: &Path) -> Result<Option<AppCredentials>> {
    let contents = match fs::read(path) {
        Ok(contents) => contents,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error).context("Не удалось прочитать настройки SoundCloud"),
    };
    let value: Value =
        serde_json::from_slice(&contents).context("Настройки SoundCloud повреждены")?;
    credentials_from_app(&value)
        .context("В настройках SoundCloud нет Client ID/Secret")
        .map(Some)
}

fn write_credentials(path: &Path, credentials: &AppCredentials) -> Result<()> {
    write_secret_json(
        path,
        &json!({
            "client_id": credentials.client_id,
            "client_secret": credentials.client_secret,
            "redirect_uri": credentials.redirect_uri,
            "credentials": credentials.credentials_urn,
            "name": credentials.name,
        }),
    )
}

fn confirm_redirect_change(name: Option<&str>) -> Result<bool> {
    println!(
        "Найдено существующее API-приложение «{}».",
        name.unwrap_or("без названия")
    );
    println!("Для входа Tplayer должен установить redirect URI:");
    println!("{DEFAULT_REDIRECT_URI}");
    print!("Продолжить? [y/N] ");
    io::stdout().flush()?;
    let mut answer = String::new();
    io::stdin().read_line(&mut answer)?;
    Ok(matches!(
        answer.trim().to_ascii_lowercase().as_str(),
        "y" | "yes" | "д" | "да"
    ))
}

fn first_env(names: &[&str]) -> Option<String> {
    names
        .iter()
        .find_map(|name| env::var(name).ok().filter(|value| !value.trim().is_empty()))
}

fn http_client() -> Result<Client> {
    Client::builder()
        .user_agent(concat!("tplayer/", env!("CARGO_PKG_VERSION")))
        .timeout(Duration::from_secs(30))
        .build()
        .context("Не удалось создать HTTP-клиент")
}

pub(crate) async fn open_browser(url: &str) {
    let result = Command::new("xdg-open")
        .arg(url)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
    if result.is_err() {
        eprintln!("Браузер не открылся автоматически. Откройте ссылку выше вручную.");
    }
}

fn query_value(url: &Url, name: &str) -> Option<String> {
    url.query_pairs()
        .find_map(|(key, value)| (key == name).then(|| value.into_owned()))
}

fn structured_error_code(text: &str) -> Option<String> {
    let value: Value = serde_json::from_str(text).ok()?;
    value
        .get("errors")?
        .as_array()?
        .first()?
        .get("code")?
        .as_str()
        .map(str::to_owned)
}

fn error_detail(text: &str) -> String {
    let compact = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if compact.chars().count() > 300 {
        format!("{}…", compact.chars().take(300).collect::<String>())
    } else if compact.is_empty() {
        "неизвестная ошибка".to_owned()
    } else {
        compact
    }
}

fn token_from_response(value: &Value) -> Result<StoredToken> {
    let access_token = value
        .get("access_token")
        .and_then(Value::as_str)
        .context("SoundCloud не вернул access token")?
        .to_owned();
    let refresh_token = value
        .get("refresh_token")
        .and_then(Value::as_str)
        .map(str::to_owned);
    let expires_in = value
        .get("expires_in")
        .and_then(Value::as_u64)
        .unwrap_or(3_600);
    Ok(StoredToken {
        access_token,
        refresh_token,
        expires_at: unix_time().saturating_add(expires_in),
    })
}

fn read_token_with_migration(path: &Path) -> Result<Option<StoredToken>> {
    if let Some(token) = read_token(path)? {
        return Ok(Some(token));
    }
    let legacy = legacy_token_path()?;
    let Some(token) = read_token(&legacy)? else {
        return Ok(None);
    };
    write_token(path, &token)?;
    Ok(Some(token))
}

fn read_token(path: &Path) -> Result<Option<StoredToken>> {
    let contents = match fs::read(path) {
        Ok(contents) => contents,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error).context("Не удалось прочитать OAuth-сессию"),
    };
    let value: Value = serde_json::from_slice(&contents).context("OAuth-сессия повреждена")?;
    let access_token = value
        .get("access_token")
        .and_then(Value::as_str)
        .context("В OAuth-сессии нет access token")?
        .to_owned();
    Ok(Some(StoredToken {
        access_token,
        refresh_token: value
            .get("refresh_token")
            .and_then(Value::as_str)
            .map(str::to_owned),
        expires_at: value.get("expires_at").and_then(Value::as_u64).unwrap_or(0),
    }))
}

fn write_token(path: &Path, token: &StoredToken) -> Result<()> {
    write_secret_json(
        path,
        &json!({
            "access_token": token.access_token,
            "refresh_token": token.refresh_token,
            "expires_at": token.expires_at,
        }),
    )
}

fn write_secret_json(path: &Path, value: &Value) -> Result<()> {
    let parent = path.parent().context("Некорректный путь настроек")?;
    fs::create_dir_all(parent)?;
    let temporary = path.with_extension("json.tmp");
    let mut file = OpenOptions::new()
        .create(true)
        .truncate(true)
        .write(true)
        .mode(0o600)
        .open(&temporary)?;
    file.write_all(&serde_json::to_vec_pretty(value)?)?;
    file.flush()?;
    fs::rename(temporary, path)?;
    Ok(())
}

fn remove_if_exists(path: &Path) -> Result<()> {
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error.into()),
    }
}

fn credentials_path() -> Result<PathBuf> {
    Ok(config_home()?.join(APP_DIRECTORY).join(CREDENTIALS_FILE))
}

fn token_path() -> Result<PathBuf> {
    Ok(state_home()?.join(APP_DIRECTORY).join(TOKEN_FILE))
}

fn legacy_token_path() -> Result<PathBuf> {
    Ok(state_home()?.join(LEGACY_APP_DIRECTORY).join(TOKEN_FILE))
}

fn config_home() -> Result<PathBuf> {
    Ok(env::var_os("XDG_CONFIG_HOME")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .unwrap_or(PathBuf::from(home()?).join(".config")))
}

fn state_home() -> Result<PathBuf> {
    Ok(env::var_os("XDG_STATE_HOME")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .unwrap_or(PathBuf::from(home()?).join(".local/state")))
}

fn home() -> Result<std::ffi::OsString> {
    env::var_os("HOME").context("переменная HOME не задана")
}

fn random_urlsafe(length: usize) -> Result<String> {
    let mut bytes = vec![0_u8; length];
    fs::File::open("/dev/urandom")
        .context("Не удалось открыть системный генератор случайных чисел")?
        .read_exact(&mut bytes)?;
    Ok(URL_SAFE_NO_PAD.encode(bytes))
}

fn random_uuid() -> Result<String> {
    let mut bytes = [0_u8; 16];
    fs::File::open("/dev/urandom")?.read_exact(&mut bytes)?;
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    Ok(format!(
        "{:02x}{:02x}{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
        bytes[0], bytes[1], bytes[2], bytes[3], bytes[4], bytes[5], bytes[6], bytes[7],
        bytes[8], bytes[9], bytes[10], bytes[11], bytes[12], bytes[13], bytes[14], bytes[15]
    ))
}

fn unix_time() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn token_response_uses_expiration_and_refresh_token() {
        let value = json!({
            "access_token": "access",
            "refresh_token": "refresh",
            "expires_in": 120
        });
        let token = token_from_response(&value).expect("token should be parsed");
        assert_eq!(token.access_token, "access");
        assert_eq!(token.refresh_token.as_deref(), Some("refresh"));
        assert!(token.expires_at >= unix_time() + 119);
    }

    #[test]
    fn pkce_material_is_url_safe() {
        let verifier = random_urlsafe(48).expect("random verifier");
        assert!(verifier.len() >= 64);
        assert!(verifier
            .chars()
            .all(|character| character.is_ascii_alphanumeric() || matches!(character, '-' | '_')));
    }

    #[test]
    fn direct_and_legacy_auth_commands_are_recognized() {
        assert!(is_auth_command(&["tp".to_owned(), "login".to_owned()]));
        assert!(is_auth_command(&[
            "tp".to_owned(),
            "auth".to_owned(),
            "status".to_owned()
        ]));
    }

    #[test]
    fn app_credentials_are_parsed() {
        let value = json!({
            "client_id": "id",
            "client_secret": "secret",
            "redirect_uri": DEFAULT_REDIRECT_URI,
            "credentials": "soundcloud:credentials:1",
            "name": "Tplayer"
        });
        let credentials = credentials_from_app(&value).expect("credentials");
        assert_eq!(credentials.client_id, "id");
        assert_eq!(credentials.redirect_uri, DEFAULT_REDIRECT_URI);
    }
}
