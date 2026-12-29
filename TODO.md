# WaveView — plan razvoja

## Gde smo sa 0.2.0

Najviše smisla ima razvijati WaveView za korisnike koji često objašnjavaju nešto na snimku ekrana ili proveravaju grafiku. U istom prozoru mogu da označe detalj, očitaju boju i kopiraju rezultat. Pregled funkcija ne govori koji je program brži. Za to još nemamo uporediva merenja.

| Program | Šta već nudi | Gde je WaveView |
|---|---|---|
| [LXImage-Qt](https://github.com/lxqt/lximage-qt) | Pregled slika i snimanje ekrana u LXQt-u | Najbliži po nameni. Uz snimanje nudimo pregled pojedinačnih kanala i RGBA vrednosti. Snimanje na Wayland-u još treba potvrditi na stvarnom sistemu. |
| [Gwenview](https://apps.kde.org/gwenview/) | Pregled kolekcija, anotacije i korekcije osvetljenja, kontrasta i game | Imamo osnovne oznake i isecanje. Za korekciju fotografija Gwenview ima širi izbor alata. |
| [Oculante](https://github.com/woelper/oculante/releases) | Histogram i podrška za više RAW formata | Imamo histogram i pregled piksela i kanala. Za rad sa RAW fotografijama Oculante je bolji izbor. |

## P0 — pre prvog preporučenog izdanja

- [ ] Ručno proveriti zaštitu izmena pri listanju, otvaranju drugog fajla i izlasku. Ponuditi čuvanje, odbacivanje i odustajanje. Posle greške pri upisu zadržati sliku i istoriju.
- [ ] Testirati čuvanje kopije pa poništavanje izmene. Zvezdica mora da prati razliku u odnosu na sačuvanu verziju čak i posle 21 izmene.
- [x] U CI pokrenuti `cargo test --locked` i `cargo build --release --locked` na Linuxu. Proveriti i `waveview --version` iz paketa napravljenog sa `makepkg`.
- [ ] Proveriti ceo ekran i oblast na X11 i labwc-u, aktivni prozor na X11, dva monitora i različita skaliranja. Uporediti dimenzije PNG-a sa izborom i proveriti sadržaj klipborda.
- [ ] Proveriti poreklo ikonica i dodati tekst MIT licence sa potvrđenim nosiocem prava.

## P1 — odziv i kompatibilnost

- [ ] Izmeriti vreme do prve slike, kašnjenje pri listanju (medijana i p95) i vršnu memoriju za sva četiri programa na istoj mašini. Koristiti isti folder sa 1.000 JPEG-ova i ponoviti pet puta uz odvojene rezultate za hladan i zagrejan keš.
- [x] Virtuelizovati donju traku i dekodirati sličice u blizini vidljivog dela liste.
- [ ] Izmeriti odziv i memoriju tokom skrolovanja kroz 10.000 fotografija.
- [x] Ograničiti istoriju na 256 MiB i 20 koraka. Zadržati poslednji korak i kada sam prelazi limit.
- [ ] Dodati snimanje preko XDG Desktop Portala za kompozitore bez wlr-screencopy. Proveriti odbijenu dozvolu i otkazivanje.

## P2 — sledeće funkcije

- [x] Dodati prevlačenje jedne ili više slika na X11.
- [ ] Proveriti prevlačenje iz fajl menadžera i dodati podršku na Wayland-u.
- [ ] Dodati ponovno otvaranje izmenjenog fajla sa diska.
- [x] Dodati histogram svetline i RGBA kanala u panel sa informacijama.
- [ ] Dodati poređenje dve slike sa povezanim zumom i pomeranjem.
- [ ] Proceniti AVIF, HEIC i JPEG XL po dodatnim zavisnostima, brzini i veličini paketa.
