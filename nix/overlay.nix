{ ... }:
{
  flake.overlays.default = final: _prev: {
    agency-manager = final.callPackage ./_package.nix { };
  };
}
