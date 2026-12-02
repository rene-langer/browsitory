//! Spell checking in the Linux window (#1291). WebKitGTK checks spelling only once the app turns
//! it on for the web context, with the dictionaries' languages; WKWebView (macOS) and WebView2
//! (Windows) check `spellcheck` fields on their own. Tauri doesn't expose the web context, so this
//! reaches it through `webkit2gtk`. The **Check spelling** setting (`[commit_message]
//! spell_check`) turns it on and off; the fields' `spellcheck` attributes still decide which
//! fields are checked.

/// The languages to check, from the locale as GLib reads it for messages (`LANGUAGE`, a
/// colon-separated list, then `LC_ALL`, `LC_MESSAGES`, `LANG`): each `de_DE` style name without
/// its codeset or modifier, `C` and `POSIX` left out, each once. Empty: WebKit's default.
// Only the Linux window reads them; the tests run everywhere.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub(crate) fn languages(var: impl Fn(&str) -> Option<String>) -> Vec<String> {
    let names = ["LANGUAGE", "LC_ALL", "LC_MESSAGES", "LANG"]
        .into_iter()
        .filter_map(&var)
        .find(|value| !value.is_empty())
        .unwrap_or_default();
    let mut languages: Vec<String> = Vec::new();
    for name in names.split(':') {
        let language = name.split(['.', '@']).next().unwrap_or_default();
        if language.is_empty() || language == "C" || language == "POSIX" {
            continue;
        }
        if !languages.iter().any(|known| known == language) {
            languages.push(language.to_string());
        }
    }
    languages
}

/// Turns spell checking in every window on or off, with the locale's languages.
pub(crate) fn apply<R: tauri::Runtime>(app: &tauri::AppHandle<R>, enabled: bool) {
    #[cfg(target_os = "linux")]
    {
        use tauri::Manager;
        for window in app.webview_windows().into_values() {
            let languages = languages(|name| std::env::var(name).ok());
            let applied = window.with_webview(move |webview| {
                use webkit2gtk::{WebContextExt, WebViewExt};
                let Some(context) = webview.inner().context() else {
                    return;
                };
                if !languages.is_empty() {
                    let names: Vec<&str> = languages.iter().map(String::as_str).collect();
                    context.set_spell_checking_languages(&names);
                }
                context.set_spell_checking_enabled(enabled);
            });
            if let Err(err) = applied {
                log::warn!("spell checking: {err}");
            }
        }
    }
    #[cfg(not(target_os = "linux"))]
    let _ = (app, enabled);
}

#[cfg(test)]
mod tests {
    use super::languages;

    fn env<'a>(vars: &'a [(&'a str, &'a str)]) -> impl Fn(&str) -> Option<String> + 'a {
        move |name| {
            vars.iter()
                .find(|(key, _)| *key == name)
                .map(|(_, value)| value.to_string())
        }
    }

    #[test]
    fn takes_the_language_of_lang_without_its_codeset() {
        assert_eq!(languages(env(&[("LANG", "de_DE.UTF-8")])), vec!["de_DE"]);
    }

    #[test]
    fn language_lists_several_and_comes_first() {
        assert_eq!(
            languages(env(&[
                ("LANGUAGE", "de_DE:en_GB.utf8:de_DE"),
                ("LANG", "fr_FR.UTF-8"),
            ])),
            vec!["de_DE", "en_GB"]
        );
    }

    #[test]
    fn lc_all_comes_before_lc_messages_and_lang() {
        let vars = [
            ("LC_ALL", "nl_NL.UTF-8"),
            ("LC_MESSAGES", "sv_SE.UTF-8"),
            ("LANG", "fr_FR.UTF-8"),
        ];
        assert_eq!(languages(env(&vars)), vec!["nl_NL"]);
        assert_eq!(languages(env(&vars[1..])), vec!["sv_SE"]);
    }

    #[test]
    fn an_empty_variable_is_skipped() {
        assert_eq!(
            languages(env(&[
                ("LANGUAGE", ""),
                ("LC_ALL", ""),
                ("LANG", "pt_BR.UTF-8")
            ])),
            vec!["pt_BR"]
        );
    }

    #[test]
    fn drops_a_modifier() {
        assert_eq!(
            languages(env(&[("LANG", "sr_RS.UTF-8@latin")])),
            vec!["sr_RS"]
        );
    }

    #[test]
    fn the_c_locale_names_no_language() {
        assert!(languages(env(&[("LANG", "C.UTF-8")])).is_empty());
        assert!(languages(env(&[("LC_ALL", "POSIX")])).is_empty());
        assert!(languages(env(&[])).is_empty());
    }
}
