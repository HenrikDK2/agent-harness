# The program as it is shipped: static, one file for each kind of processor, as agent-ARCH-linux.
# The compilers for both come ready from nixpkgs' cache, so only the program is built: keep it that way when you change this.
{ pkgs }:
let
  here = pkgs.stdenv.hostPlatform.uname.processor;
  source = pkgs.lib.fileset.toSource {
    root = ./.;
    # The program carries the rules, the skills and the workflows.
    fileset = pkgs.lib.fileset.unions [ ./Cargo.toml ./Cargo.lock ./crates ./AGENTS.md ./skills ./workflows ];
  };
  build = arch: cross:
    let
      platform = if arch == here then pkgs.pkgsStatic.rustPlatform else cross.rustPlatform;
    in
    platform.buildRustPackage {
      pname = "agent";
      version = "1";
      src = source;
      cargoLock.lockFile = ./Cargo.lock;
      doCheck = false;
      # Built on the computer that uses it: no cache has it, and a check for what has to be compiled passes it over.
      preferLocalBuild = true;
      allowSubstitutes = false;
      env.RUSTFLAGS = "-C target-feature=+crt-static";
    };
  builds = {
    x86_64 = build "x86_64" pkgs.pkgsCross.musl64;
    aarch64 = build "aarch64" pkgs.pkgsCross.aarch64-multiplatform-musl;
  };
in
# All that is released, or one of: `program` (for this computer, what a NixOS rebuild installs), `x86_64`, `aarch64`.
pkgs.linkFarm "agent" (pkgs.lib.mapAttrsToList (arch: built: { name = "agent-${arch}-linux"; path = "${built}/bin/agent"; }) builds)
// builds // { program = builds.${here}; }
