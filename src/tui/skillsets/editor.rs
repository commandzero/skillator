//! Staged cross-source member selection in the Library editor.

use super::super::model::{Action, Effect};
use crate::domain::{SkillKey, SkillPath, SkillsetId};
use crate::library::LibrarySnapshot;
use crate::skillsets::Skillset;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Editor {
    pub(crate) id: Option<SkillsetId>,
    pub(crate) name: String,
    pub(crate) search: String,
    pub(crate) name_focused: bool,
    pub(crate) cursor: usize,
    pub(crate) entries: Vec<MemberChoice>,
    checked: BTreeSet<SkillKey>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct MemberChoice {
    pub(crate) key: SkillKey,
    pub(crate) label: String,
    pub(crate) available: bool,
}

impl Editor {
    pub(crate) fn key_action(&self, key: crossterm::event::KeyEvent) -> Option<Action> {
        use crossterm::event::{KeyCode, KeyModifiers};
        if !matches!(key.modifiers, KeyModifiers::NONE | KeyModifiers::SHIFT) {
            return None;
        }
        match key.code {
            KeyCode::Tab | KeyCode::BackTab => Some(Action::SkillsetSwitchInput),
            KeyCode::Down => Some(Action::MoveDown),
            KeyCode::Up => Some(Action::MoveUp),
            KeyCode::Char(' ') if !self.name_focused => Some(Action::Toggle),
            KeyCode::Char(character) => Some(Action::Input(character)),
            KeyCode::Backspace => Some(Action::Backspace),
            KeyCode::Enter => Some(Action::Confirm),
            KeyCode::Esc => Some(Action::Escape),
            _ => None,
        }
    }

    pub(crate) fn new(existing: Option<&Skillset>, library: &LibrarySnapshot) -> Self {
        let checked: BTreeSet<_> = existing
            .into_iter()
            .flat_map(|set| set.members.iter().cloned())
            .collect();
        let mut entries = BTreeMap::new();
        for source in library.sources() {
            for skill in source.skills() {
                let Ok(path) = SkillPath::parse(skill.path()) else {
                    continue;
                };
                let key = SkillKey::new(source.key().clone(), path);
                if library.resolve(&key).is_some() {
                    entries.insert(key, (skill.name().unwrap_or(skill.path()).to_owned(), true));
                }
            }
        }
        for skill in &checked {
            entries
                .entry(skill.clone())
                .or_insert_with(|| (skill.path().to_string(), false));
        }
        let entries = entries
            .into_iter()
            .map(|(key, (name, available))| MemberChoice {
                label: format!("{name} · {}:{}", key.source(), key.path()),
                key,
                available,
            })
            .collect();
        Self {
            id: existing.map(|set| set.id.clone()),
            name: existing.map(|set| set.name.clone()).unwrap_or_default(),
            search: String::new(),
            name_focused: existing.is_none(),
            cursor: 0,
            entries,
            checked,
        }
    }

    pub(crate) fn visible(&self) -> Vec<usize> {
        let needle = self.search.to_lowercase();
        self.entries
            .iter()
            .enumerate()
            .filter_map(|(index, entry)| {
                entry
                    .label
                    .to_lowercase()
                    .contains(&needle)
                    .then_some(index)
            })
            .collect()
    }

    pub(crate) fn checked(&self, index: usize) -> bool {
        self.checked.contains(&self.entries[index].key)
    }

    pub(crate) fn count(&self) -> usize {
        self.checked.len()
    }

    pub(crate) fn update(&mut self, action: Action) {
        match action {
            Action::SkillsetFocusName => self.name_focused = true,
            Action::SkillsetFocusSearch => self.name_focused = false,
            Action::SkillsetSwitchInput => self.name_focused = !self.name_focused,
            Action::Input(character) if self.name_focused => self.name.push(character),
            Action::Input(character) => {
                self.search.push(character);
                self.cursor = 0;
            }
            Action::Backspace if self.name_focused => {
                self.name.pop();
            }
            Action::Backspace => {
                self.search.pop();
                self.cursor = 0;
            }
            Action::MoveUp => {
                self.name_focused = false;
                self.cursor = self.cursor.saturating_sub(1);
            }
            Action::MoveDown => {
                self.name_focused = false;
                self.cursor = (self.cursor + 1).min(self.visible().len().saturating_sub(1));
            }
            Action::Toggle => {
                if let Some(index) = self.visible().get(self.cursor) {
                    self.toggle(*index);
                }
            }
            Action::SkillsetPick(index) => {
                if let Some(position) = self
                    .visible()
                    .iter()
                    .position(|candidate| *candidate == index)
                {
                    self.cursor = position;
                    self.name_focused = false;
                    self.toggle(index);
                }
            }
            _ => {}
        }
    }

    fn toggle(&mut self, index: usize) {
        let entry = &self.entries[index];
        if !self.checked.remove(&entry.key) && entry.available {
            self.checked.insert(entry.key.clone());
        }
    }

    pub(crate) fn into_effect(self) -> Effect {
        Effect::StageSkillset {
            id: self.id,
            name: self.name,
            members: self.checked.into_iter().collect(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tui::interaction::InteractionMap;
    use crate::tui::model::{Model, Overlay, Workspace};
    use crate::tui::{reducer, render};

    #[test]
    fn rendered_picker_toggles_a_filtered_member_and_stages_on_confirmation() {
        let skills = ["local/one", "local/two"].map(|source| {
            SkillKey::new(
                crate::domain::SourceKey::parse(source).unwrap(),
                SkillPath::parse("tdd").unwrap(),
            )
        });
        let editor = Editor {
            id: None,
            name: "development".to_owned(),
            search: "local/two".to_owned(),
            name_focused: false,
            cursor: 0,
            entries: skills
                .iter()
                .map(|skill| MemberChoice {
                    key: skill.clone(),
                    label: skill.source().to_string(),
                    available: true,
                })
                .collect(),
            checked: BTreeSet::new(),
        };
        let mut model = Model::new(Workspace::Library, Vec::new());
        model.overlay = Overlay::SkillsetEditor(Box::new(editor));
        let mut terminal =
            ratatui::Terminal::new(ratatui::backend::TestBackend::new(100, 32)).unwrap();
        let mut map = InteractionMap::default();
        terminal
            .draw(|frame| render::render(frame, &model, &mut map))
            .unwrap();
        let actions = (0..32).flat_map(|y| (0..100).map(move |x| (x, y)));
        let choose = actions
            .filter_map(|(x, y)| map.action_at(x, y))
            .find(|action| *action == Action::SkillsetPick(1))
            .unwrap();
        assert!(reducer::reduce(&mut model, choose).is_empty());
        assert_eq!(
            reducer::reduce(&mut model, Action::Confirm),
            [Effect::StageSkillset {
                id: None,
                name: "development".to_owned(),
                members: vec![skills[1].clone()]
            }]
        );
    }
}
