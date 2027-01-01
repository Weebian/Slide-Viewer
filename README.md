# Slide Player
Build on Windows (needs rustup and the Visual Studio C++ Build Tools):

    $env:RUSTFLAGS="-C target-feature=+crt-static"
    cargo build --release

Result: target\release\player.exe. Copy it to a PC or USB stick.
Keys: Right/Space next, Left previous, F5 start, Esc end, B black.
