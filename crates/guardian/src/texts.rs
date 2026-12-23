//! The guardian's few words, in Spanish and English. The language follows MURMURIA_LANG, else the system's.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lang {
    Es,
    En,
}

impl Lang {
    pub fn detect() -> Self {
        let tag = std::env::var("MURMURIA_LANG")
            .ok()
            .or_else(sys_locale::get_locale)
            .unwrap_or_default();
        Self::from_tag(&tag)
    }

    fn from_tag(tag: &str) -> Self {
        if tag.to_ascii_lowercase().starts_with("es") {
            Lang::Es
        } else {
            Lang::En
        }
    }

    /// The panel's choice (`es`, `en` or `system`) over the system's language.
    pub fn from_choice(choice: &str) -> Self {
        match choice {
            "es" => Lang::Es,
            "en" => Lang::En,
            _ => Self::detect(),
        }
    }
}

pub struct Texts {
    pub open: &'static str,
    pub panic: &'static str,
    pub resume: &'static str,
    pub wait: &'static str,
    pub quit: &'static str,
    pub idle: &'static str,
    pub frozen: &'static str,
    pub killed: &'static str,
    pub guard_frozen: &'static str,
    pub low_memory: &'static str,
}

/// The tray menu's entries, top to bottom: the id its events use, or `None` for a separator.
pub const MENU: [Option<&str>; 7] = [
    Some("open"),
    None,
    Some("panic"),
    Some("resume"),
    Some("wait"),
    None,
    Some("quit"),
];

impl Texts {
    /// The label of a tray menu item, by its id in [`MENU`].
    pub fn label(&self, id: &str) -> Option<&'static str> {
        Some(match id {
            "open" => self.open,
            "panic" => self.panic,
            "resume" => self.resume,
            "wait" => self.wait,
            "quit" => self.quit,
            _ => return None,
        })
    }

    /// Every tray menu item with its label, in menu order without the separators: what the menu is built and
    /// relabelled from.
    pub fn menu_labels(&self) -> Vec<(&'static str, &'static str)> {
        MENU.iter()
            .flatten()
            .filter_map(|id| Some((*id, self.label(id)?)))
            .collect()
    }
}

pub fn texts(lang: Lang) -> &'static Texts {
    match lang {
        Lang::Es => &ES,
        Lang::En => &EN,
    }
}

static ES: Texts = Texts {
    open: "Abrir Murmuria",
    panic: "Pánico: congelar todo (Ctrl+Alt+Shift+M)",
    resume: "Reanudar",
    wait: "Esperar 10 minutos más",
    quit: "Salir (detiene todo lo que Murmuria lanzó)",
    idle: "Murmuria",
    frozen: "Murmuria: todo congelado. Pulsa pánico otra vez en 10 s para matarlo, o Reanudar.",
    killed: "Murmuria: todo lo que había lanzado se ha detenido.",
    guard_frozen: "Murmuria: trabajo congelado por falta de memoria; se reanuda solo.",
    low_memory: "Murmuria: sigue faltando memoria y no queda nada que congelar.",
};

static EN: Texts = Texts {
    open: "Open Murmuria",
    panic: "Panic: freeze everything (Ctrl+Alt+Shift+M)",
    resume: "Resume",
    wait: "Wait 10 more minutes",
    quit: "Quit (stops everything Murmuria started)",
    idle: "Murmuria",
    frozen: "Murmuria: everything is frozen. Press panic again within 10 s to kill it, or Resume.",
    killed: "Murmuria: everything it had started has been stopped.",
    guard_frozen: "Murmuria: work frozen because memory is short; it resumes by itself.",
    low_memory: "Murmuria: memory is still short and there is nothing left to freeze.",
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_languages_fill_every_text() {
        for t in [texts(Lang::Es), texts(Lang::En)] {
            for s in [
                t.open,
                t.panic,
                t.resume,
                t.wait,
                t.quit,
                t.idle,
                t.frozen,
                t.killed,
                t.guard_frozen,
                t.low_memory,
            ] {
                assert!(!s.trim().is_empty());
            }
        }
        assert_ne!(texts(Lang::Es).panic, texts(Lang::En).panic);
    }

    #[test]
    fn the_tray_menu_has_labels_in_spanish_and_english() {
        let es = texts(Lang::Es).menu_labels();
        let en = texts(Lang::En).menu_labels();
        assert_eq!(
            es,
            [
                ("open", "Abrir Murmuria"),
                ("panic", "Pánico: congelar todo (Ctrl+Alt+Shift+M)"),
                ("resume", "Reanudar"),
                ("wait", "Esperar 10 minutos más"),
                ("quit", "Salir (detiene todo lo que Murmuria lanzó)"),
            ]
        );
        assert_eq!(
            en,
            [
                ("open", "Open Murmuria"),
                ("panic", "Panic: freeze everything (Ctrl+Alt+Shift+M)"),
                ("resume", "Resume"),
                ("wait", "Wait 10 more minutes"),
                ("quit", "Quit (stops everything Murmuria started)"),
            ]
        );
        // every menu item has a label, and switching the language changes each one
        assert_eq!(es.len(), MENU.iter().flatten().count());
        assert!(es.iter().zip(&en).all(|(e, n)| e.0 == n.0 && e.1 != n.1));
        assert_eq!(texts(Lang::Es).label("separator"), None);
    }

    #[test]
    fn the_panel_choice_beats_the_system() {
        assert_eq!(Lang::from_choice("es"), Lang::Es);
        assert_eq!(Lang::from_choice("en"), Lang::En);
        assert_eq!(Lang::from_tag("es-ES"), Lang::Es);
        assert_eq!(Lang::from_tag("de-DE"), Lang::En);
    }
}
