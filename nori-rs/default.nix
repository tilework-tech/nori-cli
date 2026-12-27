{
  openssl,
  rustPlatform,
  pkg-config,
  lib,
  ...
}:
rustPlatform.buildRustPackage (_: {
  env = {
    PKG_CONFIG_PATH = "${openssl.dev}/lib/pkgconfig:$PKG_CONFIG_PATH";
    # Overrides the rustflags in .cargo/config.toml, which require mold.
    RUSTFLAGS = "";
  };
  pname = "nori-rs";
  version = "0.0.0";
  cargoLock.lockFile = ./Cargo.lock;
  doCheck = false;
  src = ./.;
  nativeBuildInputs = [
    pkg-config
    openssl
  ];

  cargoLock.outputHashes = {
    "crossterm-0.29.0" = "sha256-CuoDnDiCbmDghwXAqfwWVsunbuyD4lIm81vUYMMU1ws=";
  };

  meta = with lib; {
    description = "Nori command‑line interface rust implementation";
    license = licenses.asl20;
    homepage = "https://github.com/tilework-tech/nori-cli";
    mainProgram = "nori";
  };
})
