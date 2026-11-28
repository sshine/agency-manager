{ inputs, ... }:
{
  imports = [ inputs.devshell.flakeModule ];
  perSystem =
    {
      config,
      pkgs,
      lib,
      ...
    }:
    let
      rust-toolchain = pkgs.rust-bin.fromRustupToolchainFile ../rust-toolchain.toml;
    in
    {
      devshells.default = {
        packages = [
          rust-toolchain
          config.treefmt.build.wrapper
          config.treefmt.build.programs.mdformat
          config.hk-nix.package
          pkgs.cargo-readme
          pkgs.deadnix
          pkgs.diffutils
          pkgs.git
          pkgs.gnutar
          pkgs.libiconv
          pkgs.jq
          pkgs.just
          pkgs.stdenv.cc
        ];

        env = [
          {
            name = "RUST_BACKTRACE";
            value = "1";
          }
        ]
        # libyaml links libiconv explicitly. Nix's Darwin clang does not
        # search the SDK for it, so point rustc at nixpkgs' copy.
        ++ lib.optionals pkgs.stdenv.hostPlatform.isDarwin [
          {
            name = "RUSTFLAGS";
            value = "-L native=${pkgs.libiconv}/lib";
          }
        ];

        devshell.motd = "";
        devshell.startup.hk.text = config.hk-nix.shellHook;
      };
    };
}
