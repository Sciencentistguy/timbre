{
  lib,
  swiftPackages,
  swift,
  swiftpm,
  cargo,
  rustc,
  rustPlatform,
  apple-sdk_27,
  cctools,
  makeWrapper,
  rcodesign,
}:

swiftPackages.stdenv.mkDerivation {
  pname = "timbre";
  version = "0.1.0";

  src = lib.fileset.toSource {
    root = ./.;
    fileset = lib.fileset.unions [
      ./LICENCE
      ./Package.swift
      ./Resources
      ./Sources
      ./Tests
      ./scripts/make-icon.swift
    ];
  };

  cargoRoot = "Sources/CEngine";
  cargoDeps = rustPlatform.importCargoLock { lockFile = ./Sources/CEngine/Cargo.lock; };

  nativeBuildInputs = [
    swift
    swiftpm
    cargo
    rustc
    rustPlatform.cargoSetupHook
    makeWrapper
    rcodesign
  ];
  buildInputs = [ apple-sdk_27 ];

  preBuild = ''
    cargo build --release --offline --target aarch64-apple-darwin \
      --manifest-path $cargoRoot/Cargo.toml --target-dir .build/cargo
  '';

  postBuild = ''
    swiftc -target arm64-apple-macos15.0 scripts/make-icon.swift -o make-icon
    ./make-icon Timbre.icns
  '';

  installPhase = ''
    runHook preInstall

    app=$out/Applications/Timbre.app
    install -Dm755 "$(swiftpmBinPath)/Timbre" $app/Contents/MacOS/Timbre
    install -Dm644 Resources/Info.plist $app/Contents/Info.plist
    install -Dm644 -t $app/Contents/Resources Timbre.icns LICENCE

    runHook postInstall
  '';

  # The linker records the wrong SDK version, for which macOS would give the app an outdated appearance.
  # Stripping would invalidate the signature, so sign last. The wrapper runs the app from inside its bundle, which a
  # symlink would not.
  postFixup = ''
    ${lib.getExe' cctools "vtool"} -set-build-version macos 15.0 ${lib.versions.majorMinor apple-sdk_27.version} -replace \
      -output Timbre $app/Contents/MacOS/Timbre
    install -m755 Timbre $app/Contents/MacOS/Timbre
    rcodesign sign $app
    makeWrapper $app/Contents/MacOS/Timbre $out/bin/Timbre
  '';

  meta = {
    description = "A system-wide equaliser for macOS";
    license = lib.licenses.gpl3Only;
    mainProgram = "Timbre";
    platforms = [ "aarch64-darwin" ];
  };
}
