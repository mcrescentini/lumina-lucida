//! Interface language: Italian (default) or English. Every visible string is written in both
//! languages at its call site with `tx!("it", "en")` (a `&'static str`) or
//! `tf!("it {x}", "en {x}", args…)` (a formatted `String`), so a missing translation is a
//! compile error rather than a blank label. Internal keys (actions, XMP names, EXIF keys) are not
//! translated.

use std::sync::atomic::{AtomicBool, Ordering};

static EN: AtomicBool = AtomicBool::new(false);

pub fn en() -> bool {
    EN.load(Ordering::Relaxed)
}

pub fn set_english(on: bool) {
    EN.store(on, Ordering::Relaxed);
}

/// The system language: English unless the user's first preferred language is Italian.
pub fn system_is_italian() -> bool {
    if let Ok(l) = std::env::var("LANG")
        && !l.is_empty()
        && l != "C"
        && !l.starts_with("C.")
    {
        return l.starts_with("it");
    }
    #[cfg(target_os = "macos")]
    if let Ok(out) = std::process::Command::new("defaults").args(["read", "-g", "AppleLanguages"]).output() {
        let s = String::from_utf8_lossy(&out.stdout);
        if let Some(first) = s.split(['"', ',', '(', '\n', ' ']).find(|t| t.len() >= 2 && t.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')) {
            return first.starts_with("it");
        }
    }
    true
}

#[macro_export]
macro_rules! tx {
    ($it:literal, $en:literal) => {
        if $crate::i18n::en() { $en } else { $it }
    };
}

#[macro_export]
macro_rules! tf {
    ($it:literal, $en:literal $(, $a:expr)* $(,)?) => {
        if $crate::i18n::en() { format!($en $(, $a)*) } else { format!($it $(, $a)*) }
    };
}

/// EXIF summary labels (stored in Italian as keys) for display.
pub fn exif_label(k: &str) -> &str {
    if !en() {
        return k;
    }
    match k {
        "Fotocamera" => "Camera",
        "Obiettivo" => "Lens",
        "Data scatto" => "Date taken",
        "Tempo" => "Shutter",
        "Diaframma" => "Aperture",
        "Focale" => "Focal length",
        "Compensazione" => "Exposure comp.",
        "Pannello Info" => "Info panel",
        "Pannello Metadati" => "Metadata panel",
        "Pannello Keyword" => "Keywords panel",
        "Pannello Mappa" => "Map panel",
        other => other,
    }
}

/// Decoder source descriptions (Italian, also used internally) for display.
pub fn source_label(s: &str) -> String {
    if !en() {
        return s.to_string();
    }
    s.replace("Anteprima incorporata", "Embedded preview")
        .replace("RAW sviluppato", "Developed RAW")
        .replace("a metà risoluzione", "at half resolution")
        .replace("animazione di", "animation of")
        .replace("fotogrammi", "frames")
        .replace("Video (fotogramma", "Video (frame")
        .replace("PDF pagina 1", "PDF page 1")
}

/// Translation of strings kept in `const` tables (palette actions, default keys).
pub fn tr(it: &str) -> &str {
    if !en() {
        return it;
    }
    match it {
        "1 stella" => "1 star",
        "100% · schermo intero · slideshow · casuale · overlay" => "100% · full screen · slideshow · random · overlay",
        "2 stelle" => "2 stars",
        "3 stelle" => "3 stars",
        "4 stelle" => "4 stars",
        "5 stelle" => "5 stars",
        "Adatta alla finestra" => "Fit to window",
        "Annulla" => "Undo",
        "Annulla / ripeti" => "Undo / redo",
        "Apri cartella o file: open <percorso>" => "Open folder or file: open <path>",
        "Cartella attiva (tethering) sì/no" => "Hot folder (tethering) on/off",
        "Comandi" => "Commands",
        "Confronto · lente · luci/ombre · focus peaking · sviluppa RAW" => "Compare · loupe · clipping · focus peaking · develop RAW",
        "Copia / incolla metadati" => "Copy / paste metadata",
        "Deseleziona" => "Select none",
        "Destinazioni dello smistamento" => "Sort Manager destinations",
        "Duplicati e raffiche…" => "Duplicates and bursts…",
        "Elenco delle foto mostrate" => "List of the photos shown",
        "Esporta · stampa" => "Export · print",
        "Esporta…" => "Export…",
        "Etichetta blu" => "Blue label",
        "Etichetta gialla" => "Yellow label",
        "Etichetta rossa" => "Red label",
        "Etichetta verde" => "Green label",
        "Etichetta viola" => "Purple label",
        "Etichette rosso, giallo, verde, blu · viola" => "Labels red, yellow, green, blue · purple",
        "Foto casuale" => "Random photo",
        "Foto precedente" => "Previous photo",
        "Foto successiva" => "Next photo",
        "Frecce · Home/End · PagSu/PagGiù" => "Arrows · Home/End · PgUp/PgDn",
        "Galleria web…" => "Web gallery…",
        "Griglia ↔ visore · indietro" => "Grid ↔ viewer · back",
        "Importa da scheda…" => "Import from card…",
        "Invio / Spazio · Esc" => "Enter / Space · Esc",
        "Leggi un campo IPTC della foto corrente: iptc.get <campo>" => "Read an IPTC field of the current photo: iptc.get <field>",
        "Lente 100%" => "100% loupe",
        "Luci/ombre bruciate" => "Clipped highlights/shadows",
        "Metadati · keyword" => "Metadata · keywords",
        "Modelli metadati…" => "Metadata templates…",
        "Nessuna stella" => "No stars",
        "Percorso della foto corrente" => "Path of the current photo",
        "Prima foto" => "First photo",
        "Ricerca · importa da scheda" => "Search · import from card",
        "Ricerca…" => "Search…",
        "Rinomina · cestino · ruota" => "Rename · trash · rotate",
        "Rinomina…" => "Rename…",
        "Ripeti" => "Redo",
        "Ruota a destra" => "Rotate right",
        "Ruota a sinistra" => "Rotate left",
        "Scarta" => "Reject",
        "Schermo intero" => "Full screen",
        "Scrivi un campo IPTC: iptc.set <campo> <testo>" => "Write an IPTC field: iptc.set <field> <text>",
        "Seleziona tutto" => "Select all",
        "Sposta nel cestino" => "Move to trash",
        "Spostarsi" => "Move around",
        "Stampa…" => "Print…",
        "Stelle · scarta / annulla scarto" => "Stars · reject / unreject",
        "Sviluppa RAW (100% reale)" => "Develop RAW (true 100%)",
        "Tag sì/no" => "Tag on/off",
        "Togli etichetta" => "Remove label",
        "Ultima foto" => "Last photo",
        "Vista confronto" => "Compare view",
        "Vista griglia" => "Grid view",
        "Vista visore" => "Viewer",
        "Pannello Info" => "Info panel",
        "Pannello Metadati" => "Metadata panel",
        "Pannello Keyword" => "Keywords panel",
        "Pannello Mappa" => "Map panel",
        other => other,
    }
}
