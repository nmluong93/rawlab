//! Rating and flagging photos: the keys (0-5, P, X, U, and Shift+P / X / U to move on) and
//! storing the marks in the catalog.

use super::RawlabApp;
use crate::state::{Mark, Module, advance_target};

impl RawlabApp {
    /// 0-5 rate, P picks, X rejects, U unflags: the Library selection, or the photo open in
    /// Develop. With Auto advance on, or Shift held with a flag key, the next photo follows.
    /// Skipped while typing and while the crop tool owns the keys.
    pub(super) fn mark_shortcuts(&mut self, ctx: &egui::Context) {
        if ctx.egui_wants_keyboard_input() || self.panel.crop.active {
            return;
        }
        let shifted = ctx.input_mut(|i| {
            use egui::{Key, Modifiers};
            [(Key::P, 'p'), (Key::X, 'x'), (Key::U, 'u')]
                .into_iter()
                .find(|(k, _)| i.consume_key(Modifiers::SHIFT, *k))
                .and_then(|(_, c)| Mark::for_char(c))
        });
        if let Some(mark) = shifted {
            self.mark_and_advance(mark, true, ctx);
            return;
        }
        let mark = ctx.input_mut(|i| {
            use egui::{Key, Modifiers};
            [
                (Key::Num0, '0'),
                (Key::Num1, '1'),
                (Key::Num2, '2'),
                (Key::Num3, '3'),
                (Key::Num4, '4'),
                (Key::Num5, '5'),
                (Key::P, 'p'),
                (Key::X, 'x'),
                (Key::U, 'u'),
            ]
            .into_iter()
            .find(|(k, _)| i.consume_key(Modifiers::NONE, *k))
            .and_then(|(_, c)| Mark::for_char(c))
        });
        if let Some(mark) = mark {
            self.mark_and_advance(mark, self.loupe.auto_advance, ctx);
        }
    }

    /// [`Self::mark`], then, when `advance` is set and one photo was marked, move to the next
    /// photo: the next selection in the Library, the next photo opened in Develop.
    fn mark_and_advance(&mut self, mark: Mark, advance: bool, ctx: &egui::Context) {
        let current = match self.module {
            Module::Library if self.library.selection().len() == 1 => self.library.selected(),
            Module::Library => None,
            Module::Develop => self.photo.as_ref().and_then(|p| p.id),
        };
        let next = advance_target(&self.library, current).filter(|_| advance);
        if !self.mark(mark) {
            return;
        }
        let Some(next) = next.filter(|&id| self.library.photo(id).is_some()) else {
            return;
        };
        match self.module {
            Module::Library => self.library.select(Some(next)),
            Module::Develop => self.open_photo(next, ctx),
        }
    }

    /// Store a mark for the photos it applies to, then show it in the grid. Returns whether it
    /// was stored.
    pub(super) fn mark(&mut self, mark: Mark) -> bool {
        let ids = match self.module {
            Module::Library => self.library.mark_targets(),
            Module::Develop => self.photo.as_ref().and_then(|p| p.id).into_iter().collect(),
        };
        if ids.is_empty() {
            return false;
        }
        let Some(catalog) = &mut self.catalog else {
            self.status = "There is no catalog, so ratings and flags cannot be kept.".into();
            return false;
        };
        let stored = match mark {
            Mark::Rating(r) => catalog.set_rating(&ids, r),
            Mark::Flag(f) => catalog.set_flag(&ids, f),
        };
        match stored {
            Ok(()) => {
                self.library.set_mark(&ids, mark);
                self.status = mark.status(ids.len());
                true
            }
            Err(e) => {
                self.status = format!("Could not save the mark: {e}");
                false
            }
        }
    }
}
