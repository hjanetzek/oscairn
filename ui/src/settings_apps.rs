// SPDX-License-Identifier: AGPL-3.0-or-later
//! Settings' Apps page (RFC 0022 step 3): which app answers an action two or more apps offer. A row per such action,
//! its value the app chosen or "Ask each time"; a press lists the apps that offer it and "Ask each time". The choice is
//! the one a screen keeps when the musician first chooses (`apps.json` in the configuration folder, apps/mod.rs).

use crate::apps::{action_name, Registry};
use crate::menu;
use crate::settings_app::{choice, failed, head, line, row, said, faint, Ctx, Page};
use crate::{InfoLine, SettingData};
use std::path::PathBuf;

#[derive(Default)]
pub struct Apps {
    registry: Registry,
    /// The actions two or more apps offer, as the rows list them.
    actions: Vec<String>,
    /// The row whose list is open.
    choosing: Option<usize>,
    failure: String,
    /// Tests: the apps' folder and the configuration folder, instead of the shell's.
    folders: Option<(Option<PathBuf>, Option<PathBuf>)>,
    /// Tests: the data folder whose installed apps the page reads, instead of the shell's.
    #[cfg(test)]
    installed: Option<PathBuf>,
}

const ASK: &str = "Ask each time";

impl Apps {
    #[cfg(test)]
    pub fn set_folders(&mut self, apps: Option<PathBuf>, config: Option<PathBuf>) {
        self.folders = Some((apps, config));
    }

    #[cfg(test)]
    pub fn set_installed(&mut self, data: Option<PathBuf>) {
        self.installed = data;
    }

    fn chosen_name(&self, action: &str) -> String {
        let offers = self.registry.offers(action);
        self.registry.defaults.get(action).and_then(|d| offers.iter().find(|o| o.app == *d)).map_or(ASK.into(), |o| o.label())
    }
}

impl Page for Apps {
    fn open(&mut self, _c: &mut Ctx) {
        self.registry = match &self.folders {
            Some((apps, config)) => {
                let registry = Registry::load(apps.as_deref(), config.as_deref());
                #[cfg(test)]
                let registry = registry.with_installed(self.installed.as_deref());
                registry
            }
            None => Registry::found(),
        };
        self.actions = self.registry.contested();
        self.choosing = None;
        self.failure.clear();
    }

    fn rows(&self) -> Vec<SettingData> {
        if self.actions.is_empty() {
            return vec![faint(row("Choices", "None to make"))];
        }
        self.actions.iter().map(|a| choice(action_name(&self.registry, a), self.chosen_name(a))).collect()
    }

    fn info(&self, at: Option<usize>) -> Vec<InfoLine> {
        let mut lines = vec![head("Apps")];
        lines.extend(said("Where two apps or more offer to do the same thing, the one chosen here does it. Ask each time lists them when it is asked for, and keeps the one chosen."));
        if let Some(action) = at.and_then(|i| self.actions.get(i)) {
            lines.push(head("Offered by"));
            for o in self.registry.offers(action) {
                lines.push(line(&o.label()));
            }
            lines.push(head("Now"));
            lines.push(line(&self.chosen_name(action)));
        }
        if !self.failure.is_empty() {
            lines.push(head("Not saved"));
            lines.extend(failed(&self.failure));
        }
        lines
    }

    fn press(&mut self, at: usize, c: &mut Ctx) {
        let Some(action) = self.actions.get(at) else { return };
        let now = self.registry.defaults.get(action).cloned();
        let mut items = vec![menu::Item::ticked(ASK, 0, now.is_none())];
        items.extend(self.registry.offers(action).iter().enumerate().map(|(i, o)| menu::Item::ticked(o.label(), i + 1, now.as_deref() == Some(o.app.as_str()))));
        self.choosing = Some(at);
        c.menu = Some((action_name(&self.registry, action), items));
    }

    fn chosen(&mut self, id: usize, _c: &mut Ctx) {
        let Some(action) = self.choosing.take().and_then(|i| self.actions.get(i).cloned()) else { return };
        let app = if id == 0 { None } else { self.registry.offers(&action).get(id - 1).map(|o| o.app.clone()) };
        if id != 0 && app.is_none() {
            return;
        }
        self.failure = self.registry.choose(&action, app.as_deref()).err().unwrap_or_default();
    }

    fn noun(&self) -> &'static str {
        "Choices"
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::apps::{platform, Answerer, SEND_PERFORMANCE};
    use serde_json::json;

    #[test]
    fn the_page_lists_the_actions_several_apps_offer_and_keeps_the_choice() {
        let root = std::env::temp_dir().join(format!("oscairn-ui-settings-apps-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let (apps, config) = (root.join("apps"), root.join("config"));
        let mut page = Apps::default();
        page.set_folders(Some(apps.clone()), Some(config.clone()));
        let mut c = Ctx::default();
        page.open(&mut c);
        assert_eq!(page.rows().len(), 1, "nothing to choose: one faint row");
        assert!(page.rows()[0].off);
        std::fs::create_dir_all(apps.join("gig")).unwrap();
        std::fs::write(
            apps.join("gig/app.json"),
            json!({"format": "oscairn.app", "version": 1, "id": "com.example.gig", "name": "Gig Setlist", "builds": {platform(): "gig"}, "offers": [{"action": SEND_PERFORMANCE}]}).to_string(),
        )
        .unwrap();
        page.open(&mut c);
        let r = page.rows();
        assert_eq!((r.len(), r[0].label.as_str(), r[0].value.as_str()), (1, "Add to setlist", "Ask each time ›"));
        page.press(0, &mut c);
        let (title, items) = c.menu.take().unwrap();
        assert_eq!(title, "Add to setlist");
        assert_eq!(items.iter().map(|i| i.label.as_str()).collect::<Vec<_>>(), ["Ask each time", "Setlist", "Gig Setlist"]);
        page.chosen(2, &mut c);
        assert_eq!(page.rows()[0].value.as_str(), "Gig Setlist ›");
        // Kept: what the Library reads next.
        let r = Registry::load(Some(&apps), Some(&config));
        assert!(matches!(r.answerer(SEND_PERFORMANCE), Answerer::One(o) if o.app == "com.example.gig"));
        // Back to asking.
        page.press(0, &mut c);
        page.chosen(0, &mut c);
        assert!(matches!(Registry::load(Some(&apps), Some(&config)).answerer(SEND_PERFORMANCE), Answerer::Choose(_)));
    }

    #[test]
    fn installed_apps_with_unknown_or_unsigned_publishers_are_marked_in_the_list_and_chooser() {
        let root = std::env::temp_dir().join(format!("oscairn-ui-settings-apps-installed-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let (apps, config, data) = (root.join("apps"), root.join("config"), root.join("data"));
        let mut parts = Vec::new();
        for (id, name, status) in [
            ("com.example.trusted", "Trusted", "trusted"),
            ("com.example.unknown", "Unknown", "unknown"),
            ("com.example.unsigned", "Unsigned", "unsigned"),
        ] {
            let version = data.join("Apps").join(format!("{id}@1.0.0"));
            let build = version.join(platform());
            std::fs::create_dir_all(&build).unwrap();
            std::fs::write(
                build.join("app.json"),
                json!({"format": "oscairn.app", "version": 1, "id": id, "name": name, "appVersion": "1.0.0",
                    "builds": {platform(): "bin/app"}, "offers": [{"action": SEND_PERFORMANCE}], "permissions": ["library"]}).to_string(),
            )
            .unwrap();
            std::fs::write(version.join("installed.json"), json!({"status": status}).to_string()).unwrap();
            parts.push(json!({"kind": "app", "id": id, "version": "1.0.0", "platform": platform(), "permissions": ["library"], "status": status}));
        }
        std::fs::create_dir_all(&data).unwrap();
        std::fs::write(data.join("packages.json"), json!({"format": "oscairn.packages", "version": 2, "packages": [{"id": "p", "kind": "package", "parts": parts}]}).to_string()).unwrap();
        let mut page = Apps::default();
        page.set_folders(Some(apps), Some(config));
        page.set_installed(Some(data));
        let mut c = Ctx::default();
        page.open(&mut c);
        let r = page.rows();
        assert_eq!((r.len(), r[0].label.as_str(), r[0].value.as_str()), (1, "Add to setlist", "Ask each time ›"));
        let offered: Vec<String> = page.info(Some(0)).into_iter().filter(|l| !l.head).map(|l| l.text.to_string()).collect();
        assert!(offered.contains(&"Trusted".to_string()), "{offered:?}");
        assert!(offered.contains(&"Unknown (unknown publisher)".to_string()), "{offered:?}");
        assert!(offered.contains(&"Unsigned (unsigned)".to_string()), "{offered:?}");
        page.press(0, &mut c);
        let (_, items) = c.menu.take().unwrap();
        assert_eq!(
            items.iter().map(|i| i.label.as_str()).collect::<Vec<_>>(),
            ["Ask each time", "Setlist", "Trusted", "Unknown (unknown publisher)", "Unsigned (unsigned)"]
        );
        page.chosen(3, &mut c);
        assert_eq!(page.rows()[0].value.as_str(), "Unknown (unknown publisher) ›");
        let _ = std::fs::remove_dir_all(&root);
    }
}
