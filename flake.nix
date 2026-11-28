{
  description = "Tplayer — SoundCloud music player for the terminal";

  inputs.nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";

  outputs = {self, nixpkgs}: let
    systems = ["x86_64-linux" "aarch64-linux"];
    forAllSystems = nixpkgs.lib.genAttrs systems;
  in {
    packages = forAllSystems (system: let
      pkgs = import nixpkgs {inherit system;};
      source = pkgs.lib.cleanSourceWith {
        src = ./.;
        filter = path: type: let
          name = baseNameOf (toString path);
        in
          name != "target" && name != "result";
      };
    in rec {
      tplayer = pkgs.rustPlatform.buildRustPackage {
        pname = "tplayer";
        version = "0.3.0";
        src = source;

        cargoLock.lockFile = ./Cargo.lock;
        nativeBuildInputs = [pkgs.makeWrapper];

        postFixup = ''
          ln -s tplayer $out/bin/tp
          ln -s tplayer $out/bin/soundcloud-tui
          ln -s tplayer $out/bin/sct
          wrapProgram $out/bin/tplayer \
            --prefix PATH : ${pkgs.lib.makeBinPath [pkgs.cava pkgs.chafa pkgs.mpv pkgs.xdg-utils pkgs.yt-dlp]}
        '';

        meta = {
          description = "Tplayer — keyboard-first SoundCloud player for the terminal";
          license = pkgs.lib.licenses.mit;
          mainProgram = "tp";
          platforms = pkgs.lib.platforms.linux;
        };
      };
      default = tplayer;
    });

    apps = forAllSystems (system: {
      default = {
        type = "app";
        program = "${self.packages.${system}.default}/bin/tp";
        meta.description = "Launch the SoundCloud terminal player";
      };
    });

    devShells = forAllSystems (system: let
      pkgs = import nixpkgs {inherit system;};
    in {
      default = pkgs.mkShell {
        packages = [
          pkgs.cargo
          pkgs.cava
          pkgs.chafa
          pkgs.clippy
          pkgs.mpv
          pkgs.rustc
          pkgs.rustfmt
          pkgs.xdg-utils
          pkgs.yt-dlp
        ];
      };
    });

    formatter = forAllSystems (system: nixpkgs.legacyPackages.${system}.alejandra);
  };
}
