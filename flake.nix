# Development shell and Linux package of Sugarplum's Rust code.
#
# On macOS the shell deliberately avoids Nix's compiler wrapper and SDK so that
# `just check` and `just build-mach-o` use Apple's Command Line Tools (clang, ar,
# otool, MacOSX.sdk) as they hard-code.
#
# A build generates code and documentation of crates/skylight-protocol from the
# definitions of the messages, and the tests compare the types with them. They are
# in a repository of their own, at the commit that flake.lock pins. README.md says
# how to change both together.
{
  description = "Sugarplum's WindowServer, Mach relay and layer readback library";

  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";
    rust-overlay = {
      url = "github:oxalica/rust-overlay";
      inputs.nixpkgs.follows = "nixpkgs";
    };
    skylight-protocol = {
      url = "github:SugarplumProject/skylight-protocol";
      flake = false;
    };
  };

  outputs =
    {
      nixpkgs,
      rust-overlay,
      skylight-protocol,
      ...
    }:
    let
      systems = [
        "aarch64-darwin"
        "x86_64-linux"
        "aarch64-linux"
      ];
      forAllSystems =
        f:
        nixpkgs.lib.genAttrs systems (
          system:
          f (
            import nixpkgs {
              inherit system;
              overlays = [ rust-overlay.overlays.default ];
            }
          )
        );

      # The folder with the definitions of the messages, which the build scripts and the tests read. Their table is beside it.
      migDefinitions = "${skylight-protocol}/definitions";

      # The files that scripts/generator-hash.sh covers, and no others, so that another change does not change the shell.
      generatorFor =
        { lib, ... }:
        lib.fileset.toSource {
          root = ./.;
          fileset = lib.fileset.unions [
            ./scripts/generator-hash.sh
            ./crates/skylight-protocol/generate.toml
            ./crates/skylight-protocol/build.rs
            ./crates/skylight-protocol/generator/src
            (lib.fileset.fileFilter (file: file.name == "Cargo.toml") ./crates)
          ];
        };
    in
    {
      devShells = forAllSystems (
        pkgs:
        let
          inherit (pkgs) lib stdenv;

          rustToolchain = pkgs.rust-bin.stable.latest.default.override {
            extensions = [
              "rust-src"
              "rust-analyzer"
              "clippy"
              "rustfmt"
            ];
            targets = [
              "x86_64-apple-darwin"
              "x86_64-unknown-linux-gnu"
            ]
            ++ lib.optional stdenv.hostPlatform.isDarwin "aarch64-apple-darwin";
          };

          # rust-overlay propagates Nix's clang wrapper; relinking only bin/ and
          # lib/ drops it so the Darwin shell keeps using Apple's toolchain.
          toolchain = pkgs.buildEnv {
            name = "sugarplum-rust-toolchain";
            paths = [ rustToolchain ];
            pathsToLink = [
              "/bin"
              "/lib"
            ];
          };

          tools = [
            toolchain
          ]
          ++ (with pkgs; [
            gawk
            git
            just
            lychee
            python3
          ]);

          # A folder that the caller names wins, for definitions that are not pushed yet. One of another such shell does
          # not: it can be of an older flake.lock.
          shellHook = ''
            case "''${SUGARPLUM_HARNESS_MIG_DEFINITIONS:-}" in
              "" | ${builtins.storeDir}/*-source/definitions)
                export SUGARPLUM_HARNESS_MIG_DEFINITIONS=${migDefinitions}
                ;;
            esac
            # Has the build scripts run again if the generator changes without a newer mtime.
            export SUGARPLUM_BUILD_GENERATOR_HASH=$(bash ${generatorFor pkgs}/scripts/generator-hash.sh)
          '';

          # Libraries that winit/smithay load at runtime.
          runtimeLibs = with pkgs; [
            wayland
            libxkbcommon
            libGL
            libgbm
            libinput
            seatd
            systemdLibs
          ];
        in
        {
          default =
            if stdenv.hostPlatform.isDarwin then
              pkgs.mkShellNoCC {
                inherit shellHook;
                packages = tools;
              }
            else
              pkgs.mkShell {
                inherit shellHook;
                packages = tools ++ [ pkgs.pkg-config ];
                buildInputs = runtimeLibs ++ [ pkgs.libdrm ];
                LD_LIBRARY_PATH = lib.makeLibraryPath runtimeLibs;
              };
        }
      );

      packages = forAllSystems (
        pkgs:
        nixpkgs.lib.optionalAttrs pkgs.stdenv.hostPlatform.isLinux (
          let
            sugarplum-windowserver = pkgs.rustPlatform.buildRustPackage {
              pname = "sugarplum-windowserver";
              version = "0.1.0";

              src = pkgs.lib.fileset.toSource {
                root = ./.;
                fileset = pkgs.lib.fileset.unions [
                  ./Cargo.toml
                  ./Cargo.lock
                  ./crates
                ];
              };

              # The build scripts generate code from them.
              env.SUGARPLUM_HARNESS_MIG_DEFINITIONS = migDefinitions;

              # Builtin git fetching covers the pinned revisions of smithay and skylight-idl.
              cargoLock = {
                lockFile = ./Cargo.lock;
                allowBuiltinFetchGit = true;
              };

              cargoBuildFlags = [
                "-p"
                "sugarplum-windowserver"
              ];
              doCheck = false;

              nativeBuildInputs = with pkgs; [
                pkg-config
                makeWrapper
              ];
              buildInputs = with pkgs; [
                seatd
                libinput
                libgbm
                libdrm
                libGL
                libxkbcommon
                wayland
                systemdLibs
              ];

              # winit dlopens these at runtime.
              postFixup = ''
                wrapProgram $out/bin/sugarplum-windowserver \
                  --prefix LD_LIBRARY_PATH : ${
                    pkgs.lib.makeLibraryPath (
                      with pkgs;
                      [
                        wayland
                        libxkbcommon
                        libGL
                        libgbm
                        libinput
                        seatd
                      ]
                    )
                  }
              '';

              meta.mainProgram = "sugarplum-windowserver";
            };
          in
          {
            inherit sugarplum-windowserver;
            default = sugarplum-windowserver;
          }
        )
      );

      formatter = forAllSystems (pkgs: pkgs.nixfmt);
    };
}
