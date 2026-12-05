#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Lang {
    En,
    Th,
}

impl Lang {
    pub fn pick(self, en: &'static str, th: &'static str) -> &'static str {
        match self {
            Lang::En => en,
            Lang::Th => th,
        }
    }

    /// Thai when Windows' UI language is Thai, English otherwise.
    pub fn system() -> Self {
        #[cfg(windows)]
        {
            #[link(name = "kernel32")]
            unsafe extern "system" {
                fn GetUserDefaultUILanguage() -> u16;
            }
            // LANG_THAI primary language id.
            if unsafe { GetUserDefaultUILanguage() } & 0x3FF == 0x1E {
                return Lang::Th;
            }
        }
        Lang::En
    }
}
