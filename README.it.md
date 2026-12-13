<p align="center">
  <img src="assets/icon-256.png" alt="Lucida" width="128" height="128">
</p>

<h1 align="center">Lucida</h1>

<p align="center">
  <strong>Visualizzatore, selezione e metadati per foto JPEG e RAW. Velocissimo, interamente in Rust.</strong><br>
  macOS · Windows · Linux — un solo programma, niente da installare.
</p>

<p align="center">
  <a href="README.md">English</a> ·
  <a href="#scarica"><strong>Scarica</strong></a> ·
  <a href="#funzioni">Funzioni</a> ·
  <a href="#compilare-e-avviare">Compilare</a> ·
  <a href="#tasti-principali">Tasti</a> ·
  <a href="CHANGELOG.md">Novità</a> ·
  <a href="#licenza">Licenza</a>
</p>

---

Lucida nasce per chi deve **scorrere, scartare, valutare e didascalizzare** centinaia di foto in fretta:
veloce nella selezione, ricca di funzioni per i metadati. Apre le cartelle all'istante
usando le **anteprime che le fotocamere incorporano nei RAW**, scrive stelle, etichette e IPTC in **XMP
standard** leggibile da Lightroom, Bridge, Capture One e Photo Mechanic, e usa la **GPU** (Metal, Vulkan,
DirectX 12) per disegnare l'interfaccia.

![Griglia](docs/screenshots/it-grid.jpg)

## Scarica

**[⬇ Scarica l'ultima versione](https://github.com/mcrescentini/lumina-lucida/releases/latest)**

| Sistema | File da scaricare |
|:--|:--|
| macOS (Apple Silicon e Intel) | `Lucida-…-macos.dmg` |
| Windows 10/11 (64 bit) | `Lucida-…-windows-x64.msi` (installer) oppure `.zip` (portabile, senza installazione) |
| Ubuntu, Debian, Mint | `lucida_…_amd64.deb` |
| Fedora, openSUSE | `lucida-…x86_64.rpm` |
| Altre distribuzioni Linux | `lucida-…-linux-x86_64.tar.gz` |

I pacchetti non sono ancora firmati digitalmente. La prima volta che apri Lucida:
- **macOS**: se viene bloccata, vai in *Impostazioni di Sistema → Privacy e sicurezza* e premi **Apri comunque**.
- **Windows**: sull'avviso di SmartScreen premi **Ulteriori informazioni → Esegui comunque**.

Tutte le versioni: [Releases](https://github.com/mcrescentini/lumina-lucida/releases).

## Funzioni

**Interfaccia familiare e configurabile**
- Barra dei menu standard (nativa su macOS), menu contestuali su foto, cartelle, campi e keyword
- Pannelli a schede spostabili tra i quattro gruppi (Preferiti, Cartelle, Filtro, Raccolte, Esporta,
  Anteprima, Info, Metadati, Parole chiave, Mappa), spazi di lavoro, barra del percorso con avanti/indietro
- Miniature, Dettagli o Elenco; pannello **Filtro** a faccette con conteggi (tipo, stelle, etichette,
  keyword, date, fotocamera, obiettivo, ISO, focale, diaframma, tempo)

**Visualizzazione**
- Griglia di miniature, visore con zoom fino al 100% e filmstrip, schermo intero, slideshow
- Confronto di 2–4 foto con zoom sincronizzato, lente al 100%
- Focus peaking e luci/ombre bruciate per scartare al volo i mossi e le esposizioni sbagliate
- Istogramma, overlay con i dati di scatto, colori convertiti nel profilo ICC del monitor

![Visore](docs/screenshots/it-viewer.jpg)

**RAW e formati**
- Anteprime incorporate di Sony, Fujifilm, Canon, Nikon, Olympus/OM, Panasonic, DNG e altri
- Sviluppo automatico del RAW quando l'anteprima è piccola (es. DNG dei droni DJI, vecchie Sony)
- HEIC/HEIF dell'iPhone con decoder Rust: rotazioni, Display P3 → sRGB, miniature incorporate, EXIF/GPS e XMP
- JPEG, JPEG XL, PNG, TIFF, WebP e GIF animati, PSD/PSB, PDF, SVG, EXR, FITS, DDS, foto 3D MPO/JPS,
  archivi ZIP/CBZ, fotogrammi dei video

**Selezione e metadati**
- Stelle, scarto, etichette colore e tag compatibile Photo Mechanic, con annulla/ripeti
- Editor IPTC completo (titolo, didascalia, autore, copyright, luogo…), anche su più foto con valori diversi
- Modelli con variabili (`{date}`, `{camera}`, `{seq:4}`…), code replacement, keyword gerarchiche e
  libreria importabile da Lightroom
- **Modelli XMP**: importa un file `.xmp` (ad esempio un modello di Photo Mechanic o Lightroom) e
  applicalo a tutte le foto selezionate, con anteprima per scegliere campi e modo (sostituisci,
  aggiungi, solo se vuoto); salvalo come modello, o esporta qualsiasi modello come file `.xmp` per
  altri programmi
- XMP nei sidecar dei RAW (conservando le regolazioni di Lightroom) e nei JPEG, più IPTC-IIM per i software
  più vecchi; scrittura atomica, mai sui dati dell'immagine

![Confronto con focus peaking](docs/screenshots/it-compare.jpg)

![Anteprima di un modello XMP](docs/screenshots/it-xmp.jpg)

**File, ricerca, luoghi**
- Importazione da scheda con rinomina, cartelle per data, backup e modello IPTC
- Copia/sposta a gruppi RAW+JPEG+XMP, smistamento con un tasto, collezioni
- **Rinomina in batch**: testo, data e ora, numero o lettera di sequenza, metadati, nome
  cartella, sostituzione; nome originale conservato nell'XMP, compatibilità Windows/macOS/Unix, anteprima
- Indice di ricerca, ricerche salvate, duplicati, scatti simili e raffiche con lo scatto più nitido suggerito
- Mappa OpenStreetMap, geotag da clic o traccia GPX, correzione dell'ora, luogo dalle coordinate

![Mappa](docs/screenshots/it-map.jpg)

![Rinomina in batch](docs/screenshots/it-rename.jpg)

**Output e automazione**
- **Esporta**: predefiniti, posizione originale o cartella, sottocartella, nomi in conflitto,
  JPEG (qualità 0–12)/PNG/TIFF, lato lungo/corto, adatta, scala in px, cm o pollici con PPI, metodo di
  ricampionamento, rimozione della posizione, modello e parole chiave aggiuntive
- **Invio ai server**: profili FTP, FTPS (TLS) e SFTP (password o chiave SSH); invia l'originale
  (con RAW e sidecar XMP) o una copia fatta con un predefinito di esportazione, cartella remota e
  nome con variabili, coda in background con avanzamento, nuovi tentativi e ripresa; password nel
  portachiavi di sistema, foto già inviate segnate e filtrabili
- Predefinito **HEIC → JPEG** ed esportazione rapida in background trascinando le foto su un predefinito
- Nitidezza e filigrana, contact sheet PDF, stampa, galleria web
- Palette comandi, scorciatoie personalizzabili, spazi di lavoro, script Rhai, controllo remoto da
  riga di comando, cartella attiva per lo scatto tethered
- Interfaccia in italiano e inglese, tema scuro e chiaro, modalità portabile

![Metadati](docs/screenshots/it-metadata.jpg)

![Esporta](docs/screenshots/it-export.jpg)

![Server di invio](docs/screenshots/it-upload.jpg)

## Compilare e avviare

Serve solo [Rust](https://rustup.rs) (stabile). Nessuna libreria esterna.

```sh
cargo run --release -- /percorso/della/cartella   # oppure un file: si apre nel visore
cargo test -p lucida                              # test
./packaging/macos/bundle.sh                       # Lucida.app e .dmg in target/dist
```

Pacchetti per Windows (`packaging/windows/build.ps1`, ZIP e MSI) e Linux (`packaging/linux/build.sh`:
tar.gz, deb, rpm, AppImage; Flatpak in `packaging/linux/flatpak`). Il workflow `release.yml` li costruisce
tutti a ogni tag `v*`.

Riga di comando:

```sh
lucida --remote rating.set 3       # comanda un Lucida già aperto (qualsiasi azione della palette)
lucida --remote list               # foto mostrate
lucida cache maintain <cartella>   # prepara le miniature
lucida index <cartella>            # aggiunge una cartella all'indice di ricerca
lucida convert --to jpg <file|cartella…>   # HEIC → JPEG (--quality 0-12, --long-side, --out)
```

## Tasti principali

| Tasto | Azione |
|:--|:--|
| Frecce, Home/Fine, PagSu/PagGiù | Spostarsi (Maiusc estende la selezione) |
| Invio / Spazio · Esc | Griglia ↔ visore · indietro |
| 0–5 · X / U · 6–9 (Maiusc+9 viola) · T | Stelle · scarta / annulla · etichette · tag |
| C · L · J · P · D | Confronto · lente · luci/ombre · focus peaking · sviluppa RAW |
| Z / doppio clic · rotella · F | Adatta ↔ 100% · zoom · schermo intero |
| Cmd/Ctrl+K | Palette comandi |
| Cmd/Ctrl+I · Cmd/Ctrl+Maiusc+K | Metadati · keyword |
| Cmd/Ctrl+Maiusc+C / V | Copia / incolla metadati |
| Cmd/Ctrl+F · Cmd/Ctrl+Maiusc+I | Ricerca · importa da scheda |
| Cmd/Ctrl+Maiusc+E · Cmd/Ctrl+P | Esporta · stampa |
| Alt+1…9 · Cmd+Alt+1…9 | Smistamento · spazi di lavoro |

Tutti i tasti si possono cambiare in *Strumenti › Scorciatoie da tastiera*.

## Stato del progetto

Versione 0.1: tutte le funzioni elencate sono implementate e coperte da test automatici (anche su RAW reali
Sony e Fujifilm). Le modifiche fra una versione e l'altra sono elencate in [CHANGELOG.md](CHANGELOG.md) (in inglese).

## Ringraziamenti

- [PhotoSplice](https://github.com/eolix/photosplice): decoder RAW, gestione colore ICC, codec, lettore PSD,
  font e tema (MIT OR Apache-2.0)
- [Geeqie](https://www.geeqie.org/): l'elenco delle funzioni di riferimento (nessun codice copiato)
- [egui](https://github.com/emilk/egui) e [wgpu](https://wgpu.rs) per l'interfaccia,
  [hayro](https://github.com/LaurenzV/hayro), [resvg](https://github.com/linebender/resvg),
  [jxl-oxide](https://github.com/tirr-c/jxl-oxide), [redb](https://github.com/cberner/redb),
  [Rhai](https://rhai.rs) e le altre librerie in [THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md)
- Mappe © [OpenStreetMap](https://www.openstreetmap.org/copyright) contributors
- Foto degli screenshot: campioni RAW di pubblico dominio (CC0) da [raw.pixls.us](https://raw.pixls.us)

## Licenza

Realizzata da [Rootlabs](https://rootlabs.it/). Copyright © 2026 Rootlabs.

Lucida è software libero: puoi ridistribuirlo e modificarlo secondo i termini della
[GNU General Public License](LICENSE), versione 3 o (a tua scelta) successiva. È fornito senza alcuna
garanzia.

Le librerie in `crates/` (decoder RAW, gestione colore, codec, lettore PSD, decoder HEIC) mantengono la
licenza originale, MIT OR Apache-2.0, e si possono riusare a quelle condizioni.

Il nome e il logo Rootlabs sono marchi di Rootlabs: come consentito dalla sezione 7(e) della GPL, la
licenza non dà diritti sul loro uso (le versioni derivate non possono presentarsi come realizzate da Rootlabs).

Adobe, Bridge, Lightroom e Photoshop sono marchi di Adobe Inc.; Photo Mechanic è un marchio di Camera Bits, Inc.; Capture One è un marchio di Capture One A/S. Sono citati solo per indicare la compatibilità dei file: Lucida non è affiliata né approvata da loro.
