# The program as it is shipped: static, one file for each kind of processor, as agent-ARCH-linux.
# The compilers for both come ready from nixpkgs' cache, so only the program is built: keep it that way when you change this.
{ pkgs }:
let
  here = pkgs.stdenv.hostPlatform.uname.processor;
  source = pkgs.lib.fileset.toSource {
    root = ./.;
    fileset = pkgs.lib.fileset.unions [ ./Cargo.toml ./Cargo.lock ./crates ./src ./workflows ];
  };
  build = arch: cross:
    let
      platform = if arch == here then pkgs.pkgsStatic.rustPlatform else cross.rustPlatform;
    in
    {
      name = "agent-${arch}-linux";
      path = "${platform.buildRustPackage {
        pname = "agent";
        version = "1";
        src = source;
        cargoLock.lockFile = ./Cargo.lock;
        doCheck = false;
        env.RUSTFLAGS = "-C target-feature=+crt-static";
      }}/bin/agent";
    };
in
pkgs.linkFarm "agent" [
  (build "x86_64" pkgs.pkgsCross.musl64)
  (build "aarch64" pkgs.pkgsCross.aarch64-multiplatform-musl)
]
