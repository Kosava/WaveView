pkgname=waveview
pkgver=0.2.0
pkgrel=1
pkgdesc="Brz pregledač slika sa snimanjem ekrana (Rust + Slint, Wayland i X11)"
arch=('x86_64' 'aarch64')
url="https://github.com/Kosava/WaveView"
license=('MIT')
depends=('ttf-font' 'gcc-libs' 'glibc' 'fontconfig' 'freetype2' 'libxkbcommon' 'wayland' 'libxcb' 'libglvnd')
makedepends=('rust' 'cargo' 'pkgconf')
optdepends=('xdg-desktop-portal: dijalozi za otvaranje/čuvanje fajlova'
            'xdg-desktop-portal-gtk: portal backend za dijaloge'
            'mesa: OpenGL renderer')
options=('!lto')
install="${pkgname}.install"

source=()
sha256sums=()

prepare() {
    local dst="$srcdir/$pkgname-$pkgver"
    mkdir -p "$dst/app" "$dst/ui/icons"

    install -m644 "$startdir/Cargo.toml" "$dst/Cargo.toml"
    install -m644 "$startdir/build.rs"   "$dst/build.rs"
    install -m644 "$startdir"/app/*.rs   "$dst/app/"
    install -m644 "$startdir"/ui/*.slint "$dst/ui/"
    install -m644 "$startdir"/ui/icons/*.svg "$dst/ui/icons/"

    for f in Cargo.lock waveview.desktop waveview.svg LICENSE; do
        [[ -f "$startdir/$f" ]] || continue
        install -m644 "$startdir/$f" "$dst/$f"
    done

    if [[ ! -f "$dst/Cargo.lock" ]]; then
        ( cd "$dst" && cargo generate-lockfile )
    fi
}

build() {
    cd "$srcdir/$pkgname-$pkgver"
    export CARGO_HOME="$srcdir/cargo-home"
    cargo build --release --locked
}

check() {
    cd "$srcdir/$pkgname-$pkgver"
    export CARGO_HOME="$srcdir/cargo-home"
    cargo test --release --locked
}

package() {
    cd "$srcdir/$pkgname-$pkgver"

    install -Dm755 "target/release/waveview" "$pkgdir/usr/bin/waveview"

    [[ -f waveview.desktop ]] && \
        install -Dm644 waveview.desktop "$pkgdir/usr/share/applications/waveview.desktop"
    [[ -f waveview.svg ]] && \
        install -Dm644 waveview.svg "$pkgdir/usr/share/icons/hicolor/scalable/apps/waveview.svg"
    [[ -f LICENSE ]] && \
        install -Dm644 LICENSE "$pkgdir/usr/share/licenses/$pkgname/LICENSE"
    return 0
}
