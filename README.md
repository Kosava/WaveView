# WaveView

Pregledač slika za Linux sa alatima za snimanje ekrana, anotacije i proveru boja. Napisan je u Rust-u, sa Slint interfejsom na srpskom.

Za prijavu greške pokreni `waveview --screenshot-region`, izaberi oblast, dodaj strelicu ili tekst i kopiraj rezultat sa `Ctrl+C`. Za proveru grafike uvećaj sliku i pomeri kursor preko piksela da vidiš RGBA i HEX vrednosti.

**Razvojna verzija 0.2.0** · [Plan razvoja i poređenje](TODO.md) · [Izgradnja](#izgradnja) · [Prečice](#prečice)

> Zvezdica označava nesačuvane izmene. Pri listanju, otvaranju, novom snimku i izlasku WaveView nudi čuvanje, odbacivanje ili odustajanje. Za ovaj dijalog potreban je `zenity`. Pre brisanja sačuvaj ili poništi izmene.

## Funkcije

### Pregled
| | |
|---|---|
| Otvaranje | `Ctrl+O`, argument komandne linije, više fajlova odjednom (`waveview a.jpg b.png`) |
| Folder | Sve slike iz foldera, prirodno sortirane (`img2` < `img10`) |
| Zum | Točkić (ka kursoru, proporcionalan — glatko i na touchpad-u), `+` `-`, `0`/`F` prilagodi, `1`–`4` = 100–400% |
| Pan | Levi ili srednji taster + vučenje |
| Dupli klik | Prebacuje između "prilagodi" i 100% na kliknutom mestu |
| `Ctrl` + točkić | Prethodna / sledeća slika |
| Piksel na većem zumu (≥300%) | Prikazuje se kao oštri pikseli, ne zamućeno |
| Pozadina | `D` — tamna / siva / bela |
| Ceo ekran, zen režim | `F11`, `Z` (bez ikakvih kontrola) |
| Animirani GIF | Reprodukcija sa pravim kašnjenjima frejmova |

### Uređivanje i rad sa fajlovima
- **Alatna traka** sa ikonicama + statusna linija (ime, dimenzije, veličina, format, indeks, zum)
- **Sličice** dole ili levo (ili isključene), skroluju se do trenutne slike
- **Histogram** (`I`) prikazuje svetlinu od 0 do 255. Tasterima `R`, `G`, `B` i `A` izdvoji kanal, a sa `C` vrati prikaz svetline. Visina stubaca je relativna u odnosu na najčešću vrednost. Potpuno providni pikseli ulaze samo u histogram alfa kanala. Za animirani GIF koristi se prvi kadar.
- **Prevlačenje na X11** — prevuci jednu sliku za pregled njenog foldera ili više slika za pregled izbora. Nepodržani fajlovi se preskaču.
- **EXIF panel** (`I`), automatska rotacija po EXIF orijentaciji
- **Anotacije**: pravougaonik, elipsa, strelica, olovka i **tekst** (klik → ukucaj → Enter, Esc otkazuje) — 6 boja, debljina 1–20, pregled uživo
- **Crop** (`X`): povuci oblast, `Enter` primeni; **opoziv** `Ctrl+Z` (do 20 koraka i 256 MiB istorije, uz najmanje jedan korak čak i za veće slike, važi i za rotaciju/flip)
- **Rotacija / flip** (`[` `]` `H` `V`), **čuvanje kao…** (PNG/JPEG/WebP/BMP/TIFF)
- **Preimenovanje** u programu (`F2`), **brisanje u korpu** (`Del`, može da se vrati)
- **Nedavni fajlovi**, **slajdšou** (`S`), **kopiranje u klipbord** (`Ctrl+C`)
- **Snimak ekrana** (vidi dole)

### Dekodiranje i analiza
- Dekodiranje u **pozadinskoj niti** + prefetch sledeće i prethodne slike
- Ako brzo listaš, dekodira se samo poslednja tražena slika
- **Inspekcija piksela**: koordinate, RGBA i heks boja pod kursorom
- **Kanali**: `R` `G` `B` `A` (isti taster dvaput = nazad), `U` = RGB bez alfe, `C` = normalno
- Više formata: **PNG, JPEG, WebP, BMP, GIF, TIFF, ICO, TGA, QOI, PNM, HDR, EXR, SVG**

### Snimak ekrana
| Okruženje | Kako radi |
|---|---|
| **Wayland** (labwc, sway, Hyprland, river…) | `wlr-screencopy` preko biblioteke `libwayshot` |
| **X11** | `x11rb` (`GetImage` nad root prozorom), aktivni prozor preko `_NET_ACTIVE_WINDOW` |

Za izbor oblasti WaveView prvo snimi ceo ekran, pa prikaže okvir za izbor. Pre snimanja sakriva svoje prozore. Na Wayland-u proveri da li kompozitor podržava `wlr-screencopy`. Podrška za snimanje preko portala još nije ugrađena.

---

## Komandna linija (za prečice u window manageru)

```
waveview [FAJL...]                 otvori sliku
waveview --screenshot              dijalog (ceo ekran / oblast / aktivni prozor, odlaganje)
waveview --screenshot-full         ceo ekran, odmah → otvori u pregledaču
waveview --screenshot-region       izbor oblasti → otvori u pregledaču
waveview --screenshot-window       aktivni prozor (samo X11)

  --delay N      sačekaj N sekundi
  --cursor       uključi pokazivač miša (gde je podržano)
  --save DIR     sačuvaj PNG u DIR i izađi, bez prozora (ispisuje putanju)
  --copy         kopiraj u klipbord (proces čeka dok klipbord neko ne preuzme)
```

### labwc (`~/.config/labwc/rc.xml`, u `<keyboard>`)
```xml
<keybind key="Print">
  <action name="Execute"><command>waveview --screenshot-full</command></action>
</keybind>
<keybind key="S-Print">
  <action name="Execute"><command>waveview --screenshot-region</command></action>
</keybind>
<keybind key="A-Print">
  <action name="Execute"><command>waveview --screenshot</command></action>
</keybind>
<!-- bez prozora, direktno u folder + klipbord -->
<keybind key="C-Print">
  <action name="Execute"><command>waveview --screenshot-region --save $HOME/Pictures/Screenshots --copy</command></action>
</keybind>
```
Posle izmene: `labwc --reconfigure`.

### sway / Hyprland
```
# sway
bindsym Print exec waveview --screenshot-full
bindsym Shift+Print exec waveview --screenshot-region

# Hyprland
bind = , Print, exec, waveview --screenshot-full
bind = SHIFT, Print, exec, waveview --screenshot-region
```

---

## Prečice

| Taster | Akcija |
|---|---|
| `→` `Space` `PgDn` / `←` `Backspace` `PgUp` | Sledeća / prethodna |
| `Home` / `End` | Prva / poslednja |
| `+` `-` / `0` ili `F` / `1` `2` `3` `4` | Zum / prilagodi / 100–400% |
| `[` `]` / `H` `V` | Rotacija / flip horizontalno, vertikalno |
| `R` `G` `B` `A` `U` `C` | Kanali boja |
| `S` | Slajdšou (interval u `settings.json`, podrazumevano 3 s) |
| `T` | Sličice: dole → levo → isključene |
| `I` | Histogram / EXIF / informacije |
| `Z` | Zen režim |
| `D` | Pozadina |
| `F11` | Ceo ekran |
| `Esc` | Izlaz iz celog ekrana / zena / slajdšoua, inače prilagodi |
| `P` | Snimak ekrana (dijalog) |
| `X` / `Enter` / `Esc` | Crop alat / primeni crop / zatvori alat |
| `Ctrl+Z` | Poništi (crop, anotacija, rotacija…) |
| `F2` / `Del` | Preimenuj / u korpu |
| `Ctrl+O` `Ctrl+S` `Ctrl+C` `Ctrl+Q` | Otvori / sačuvaj kao / kopiraj / izlaz |

Podešavanja su u `$XDG_CONFIG_HOME/waveview/settings.json` (obično `~/.config/waveview/settings.json`). Ako fajl ne postoji, WaveView pokušava da učita stara podešavanja iz `image-viewer/settings.json` u istom konfiguracionom direktorijumu.

---

## Izgradnja

Potrebni su Rust i Cargo (stable), C alatni lanac i pkg-config.

```bash
git clone https://github.com/Kosava/WaveView.git
cd WaveView
cargo build --release --locked
./target/release/waveview slika.jpg
cargo test --locked   # testovi za dekoder, SVG, GIF, rotacija, kanali, sortiranje…
```

Arch paket: `makepkg -si` (koristi `Cargo.lock`, `--locked`).
Potrebno u radu: `ttf-dejavu` (ili bilo koji font za tekst), `fontconfig freetype2 libxkbcommon wayland libxcb libglvnd`; za dijaloge
otvaranja/čuvanja `xdg-desktop-portal` + backend (npr. `xdg-desktop-portal-gtk`).

### Struktura
```
app/main.rs        UI callback-ovi, pozadinski radnici, snimak ekrana, CLI
app/loader.rs      dekodiranje, EXIF, SVG, GIF, sličice (bez UI zavisnosti)
app/annotate.rs    anotacije (tiny-skia) i crop
app/ops.rs         rotacija, flip, kanali, čuvanje
app/screenshot.rs  Wayland (libwayshot) i X11 (x11rb) hvatanje
app/state.rs       lista slika + indeks
app/settings.rs    JSON podešavanja
ui/main.slint      glavni prozor      ui/dialogs.slint   dijalog + izbor oblasti
ui/components.slint  tema, dugmad, sličice      ui/icons/*.svg   ikonice
```

---

## Ograničenja

- **Wayland snimanje nije testirano na pravom kompozitoru** — kod se kompajlira i X11 tok je
  testiran u Xvfb-u, ali `libwayshot` putanju treba proveriti na labwc-u.
- Pokazivač miša se ne hvata na X11; na Wayland-u zavisi od kompozitora.
- Tekst je jedna linija (bez zamene reda) i koristi sistemski sans-serif font; nema numerisanih
  oznaka ni poređenja slika iz
  oculante-a. Anotacije i crop se upisuju u piksele (nije nedestruktivno), a JPEG se ponovo
  kodira pri čuvanju.
- Nema AVIF, HEIC, JPEG XL, RAW, PSD, DDS, multipage TIFF (samo prva strana).
- Prevlačenje fajlova u prozor je predviđeno za X11. Za Wayland koristi `Ctrl+O`.
- HDR/EXR se prikazuju prostim clamp + gama (bez pravog tonemapiranja).
- Sličice se dekodiraju za vidljivi deo liste i okolne slike. Imena svih fajlova i dalje se učitavaju pri otvaranju foldera.
- Prozor mora imati fokus da bi radile prečice (kao i u svakoj Slint aplikaciji).

## Licenca
MIT
