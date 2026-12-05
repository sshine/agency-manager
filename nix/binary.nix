# Prebuilt release binaries, for consumers who want agency-manager without a Rust toolchain
# entering their build closure.
#
# The pinned version deliberately trails Cargo.toml: it names the last tag whose
# artifacts are published, not whatever the working tree happens to claim. Bump it
# once a tag's Release workflow has finished; `just release-hashes <tag>` prints the
# values.
#
# The hashes are of the tarballs the release publishes, so they can be checked against
# the .sha256 assets rather than taken on faith. Systems absent from `hashes` do not get
# the package, which is what keeps it off Darwin, since the release builds only Linux.
{ ... }:
{
  perSystem =
    {
      system,
      pkgs,
      lib,
      ...
    }:
    let
      release = {
        version = "0.5.1";
        hashes = {
          "x86_64-linux" = "sha256-Wv7LV1uu6Y4GPXC+S8YxBaTuevPuR/qxtggzhjNPuTw=";
          "aarch64-linux" = "sha256-e8W1Sg/GgbXh4saOKBRKJjLoPTuyQXfibFEIzn5ghso=";
        };
      };

      triple = {
        "x86_64-linux" = "x86_64-unknown-linux-musl";
        "aarch64-linux" = "aarch64-unknown-linux-musl";
      };

      tag = "v${release.version}";

      tarball = pkgs.fetchurl {
        url = "https://github.com/sshine/agency-manager/releases/download/${tag}/agency-manager-${tag}-${triple.${system}}.tar.gz";
        hash = release.hashes.${system};
      };
    in
    lib.optionalAttrs (release.hashes ? ${system}) {
      packages.agency-manager-bin =
        pkgs.runCommand "agency-manager-bin-${release.version}"
          {
            nativeBuildInputs = [ pkgs.makeWrapper ];

            meta = {
              description = "Manage agent skills, agents and OpenCode plugins (prebuilt)";
              mainProgram = "agency-manager";
              license = with lib.licenses; [
                mit
                asl20
              ];
              platforms = lib.attrNames release.hashes;
              sourceProvenance = [ lib.sourceTypes.binaryNativeCode ];
            };
          }
          ''
            tar -xzf ${tarball}
            install -Dm755 agency-manager $out/bin/agency-manager

            wrapProgram $out/bin/agency-manager \
              --prefix PATH : ${lib.makeBinPath [ pkgs.git ]}
          '';
    };
}
