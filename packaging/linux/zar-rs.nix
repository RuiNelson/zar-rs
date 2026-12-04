{
  lib,
  rustPlatform,
  pkg-config,
  makeWrapper,
  wayland,
  libxkbcommon,
  libGL,
  xorg,
  zstd,
}:

rustPlatform.buildRustPackage {
  pname = "zar-rs";
  version = (builtins.fromTOML (builtins.readFile ../../Cargo.toml)).workspace.package.version;

  src = lib.fileset.toSource {
    root = ../..;
    fileset = lib.fileset.unions [
      ../../Cargo.toml
      ../../Cargo.lock
      ../../zarlib
      ../../zarlib-cli
      ../../zarlib-gui
      ../../apps/zcopy
      ../../zarmcp
      ../../zarmount
      ../../bindings/czarlib
      ../../bindings/cxxzarlib
      ../../bindings/pyzarlib/Cargo.toml
      ../../bindings/pyzarlib/src
      ../../bindings/wasizarlib/Cargo.toml
      ../../bindings/wasizarlib/src
      ./zarg-mime.xml
      ./dolphin-files.desktop
      ./dolphin-archives.desktop
      ./nautilus-script.sh
      ./thunar-uca.xml
      ./install-thunar-actions.py
    ];
  };
  cargoLock.lockFile = ../../Cargo.lock;

  nativeBuildInputs = [
    pkg-config
    makeWrapper
  ];
  buildInputs = [
    wayland
    xorg.libxcb
    zstd
  ];

  cargoBuildFlags = [
    "--locked"
    "--bins"
    "-p"
    "zarlib-cli"
    "-p"
    "zarlib-gui"
    "-p"
    "zarlib-zcopy"
    "-p"
    "zarmcp"
    "-p"
    "zarmount"
  ];

  # Workspace tests require additional fixtures and, for some tests, a display or FUSE.
  doCheck = false;
  doInstallCheck = true;

  postInstall = ''
    for binary in zarc zarg zcopy zarmcp zarmount; do
      test -x "$out/bin/$binary"
    done
    install -Dm644 zarlib-gui/data/zarg.desktop "$out/share/applications/zarg.desktop"
    install -Dm644 zarlib-gui/data/zarg-error.desktop "$out/share/applications/zarg-error.desktop"
    install -Dm644 zarlib-gui/assets/zarg-icon.png "$out/share/icons/hicolor/256x256/apps/zarg.png"
    install -Dm644 zarlib-gui/assets/zarg-error.png "$out/share/icons/hicolor/64x64/apps/zarg-error.png"
    install -Dm644 zarlib-gui/assets/application-x-zar.png "$out/share/icons/hicolor/64x64/mimetypes/application-x-zar.png"
    install -Dm644 packaging/linux/zarg-mime.xml "$out/share/mime/packages/zar-rs.xml"    install -Dm644 packaging/linux/dolphin-files.desktop \
      "$out/share/kio/servicemenus/zarg-files.desktop"
    install -Dm644 packaging/linux/dolphin-archives.desktop \
      "$out/share/kio/servicemenus/zarg-archives.desktop"
    install -Dm755 packaging/linux/nautilus-script.sh \
      "$out/libexec/zar-rs/nautilus-script"
    install -Dm644 packaging/linux/thunar-uca.xml \
      "$out/share/zar-rs/thunar-uca.xml"
    install -Dm755 packaging/linux/install-thunar-actions.py \
      "$out/bin/zarg-install-thunar-actions"
    mkdir -p "$out/share/nautilus/scripts"
    for script_name in \
      "ZAR - Open Archive" \
      "ZAR - Extract here" \
      "ZAR - Extract to..." \
      "ZAR - Create Archive..." \
      "ZAR - Convert to ZAR" \
      "ZAR - Mount Archive"; do
      ln -s "$out/libexec/zar-rs/nautilus-script" \
        "$out/share/nautilus/scripts/$script_name"
    done
    wrapProgram "$out/bin/zarg" --prefix LD_LIBRARY_PATH : ${
      lib.makeLibraryPath [
        libGL
        libxkbcommon
        wayland
        xorg.libX11
        xorg.libXcursor
        xorg.libXi
        xorg.libXrandr
        xorg.libxcb
      ]
    }
  '';

  installCheckPhase = ''
    runHook preInstallCheck
    "$out/bin/zarc" --version
    "$out/bin/zcopy" --version
    "$out/bin/zarmcp" --help > /dev/null
    "$out/bin/zarmount" --version
    runHook postInstallCheck
  '';

  meta = {
    description = "ZAR archive tools, graphical manager, MCP server and FUSE filesystem";
    homepage = "https://github.com/brmmm3/zar-rs";
    license = with lib.licenses; [ mit asl20 ];
    platforms = lib.platforms.linux;
    mainProgram = "zarc";
  };
}
