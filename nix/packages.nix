{ ... }:
{
  perSystem =
    { pkgs, lib, ... }:
    rec {
      checks.agency-manager = packages.default;

      packages.default = pkgs.callPackage ./_package.nix { };

      # The README advertises `nix run <url>#agency-manager`.
      packages.agency-manager = packages.default;

      apps.default = {
        type = "app";
        program = lib.getExe packages.default;
      };
    };
}
