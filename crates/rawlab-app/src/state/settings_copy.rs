//! Copy / Paste of Develop settings, Sync to the selected photos, and the choices of the Copy
//! Settings and Save Preset dialogs.

use rawlab_core::presets::Preset;
use rawlab_core::{EditRecipe, SettingGroup, copy_settings};

/// Ticked groups in a dialog.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GroupChoice(pub Vec<SettingGroup>);

impl Default for GroupChoice {
    fn default() -> Self {
        Self(SettingGroup::default_selection())
    }
}

impl GroupChoice {
    pub fn contains(&self, g: SettingGroup) -> bool {
        self.0.contains(&g)
    }

    /// Tick or untick `g`, keeping the dialog's order.
    pub fn set(&mut self, g: SettingGroup, on: bool) {
        self.0.retain(|&x| x != g);
        if on {
            self.0.push(g);
            self.0
                .sort_by_key(|x| SettingGroup::ALL.iter().position(|a| a == x));
        }
    }

    pub fn all(&mut self, on: bool) {
        self.0 = if on {
            SettingGroup::ALL.to_vec()
        } else {
            Vec::new()
        };
    }
}

/// Copied settings: the recipe they came from and which groups to paste.
#[derive(Debug, Clone, PartialEq)]
pub struct CopiedSettings {
    pub from: EditRecipe,
    pub groups: Vec<SettingGroup>,
}

impl CopiedSettings {
    /// `onto` with the copied groups pasted in.
    pub fn paste(&self, onto: &EditRecipe) -> EditRecipe {
        copy_settings(&self.from, onto, &self.groups)
    }

    /// Status line after copying.
    pub fn summary(&self) -> String {
        if self.groups.is_empty() {
            return "Nothing copied: no settings were ticked.".into();
        }
        let names: Vec<&str> = self.groups.iter().map(|g| g.label()).collect();
        format!("Copied {}. Paste with Cmd+Shift+V.", names.join(", "))
    }
}

/// A dialog about settings groups that is open.
#[derive(Debug, Clone, PartialEq)]
pub enum SettingsDialog {
    Copy(GroupChoice),
    SavePreset { name: String, groups: GroupChoice },
}

/// Build a preset from the current recipe, or say why not.
pub fn new_preset(name: &str, groups: &GroupChoice, recipe: &EditRecipe) -> Result<Preset, String> {
    let name = name.trim();
    if name.is_empty() {
        return Err("Give the preset a name.".into());
    }
    if groups.0.is_empty() {
        return Err("Tick at least one group of settings.".into());
    }
    Ok(Preset {
        name: name.into(),
        groups: groups.0.clone(),
        settings: recipe.clone(),
        lightroom: None,
    })
}

/// Status line after Sync.
pub fn sync_status(done: usize, failed: &[String]) -> String {
    let photos = |n: usize| {
        if n == 1 {
            "1 photo".to_string()
        } else {
            format!("{n} photos")
        }
    };
    match failed {
        [] => format!("Synced settings to {}.", photos(done)),
        [one] => format!("Synced settings to {}; 1 failed: {one}", photos(done)),
        many => format!(
            "Synced settings to {}; {} failed, first: {}",
            photos(done),
            many.len(),
            many[0]
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn group_choice_keeps_dialog_order() {
        let mut c = GroupChoice(Vec::new());
        c.set(SettingGroup::Crop, true);
        c.set(SettingGroup::WhiteBalance, true);
        c.set(SettingGroup::Crop, true);
        assert_eq!(c.0, vec![SettingGroup::WhiteBalance, SettingGroup::Crop]);
        c.set(SettingGroup::WhiteBalance, false);
        assert!(!c.contains(SettingGroup::WhiteBalance));
        c.all(true);
        assert_eq!(c.0.len(), SettingGroup::ALL.len());
        assert_eq!(GroupChoice::default().0, SettingGroup::default_selection());
    }

    #[test]
    fn paste_applies_only_copied_groups() {
        let copied = CopiedSettings {
            from: EditRecipe {
                exposure: 1.5,
                clarity: 20.0,
                ..Default::default()
            },
            groups: vec![SettingGroup::Tone],
        };
        let r = copied.paste(&EditRecipe::default());
        assert_eq!((r.exposure, r.clarity), (1.5, 0.0));
        assert!(copied.summary().contains("Tone"));
        assert!(
            CopiedSettings {
                groups: vec![],
                ..copied
            }
            .summary()
            .starts_with("Nothing")
        );
    }

    #[test]
    fn presets_need_a_name_and_a_group() {
        let r = EditRecipe::default();
        assert!(new_preset("  ", &GroupChoice::default(), &r).is_err());
        assert!(new_preset("A", &GroupChoice(vec![]), &r).is_err());
        let p = new_preset(" Warm ", &GroupChoice(vec![SettingGroup::WhiteBalance]), &r).unwrap();
        assert_eq!(p.name, "Warm");
    }

    #[test]
    fn sync_messages() {
        assert_eq!(sync_status(1, &[]), "Synced settings to 1 photo.");
        assert!(sync_status(3, &["x: busy".into()]).contains("1 failed: x: busy"));
        assert!(sync_status(2, &["a".into(), "b".into()]).contains("2 failed, first: a"));
    }
}
