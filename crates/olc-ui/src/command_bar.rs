//! Eos-style command line bar and global console keyboard shortcut routing.

use eframe::egui::{self, Color32, Key, RichText, Stroke};
use olc_core::CoreApp;

use crate::theme::DARK;

/// Visual severity of the latest command line feedback.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CommandStatus {
    Info(String),
    Success(String),
    Error(String),
}

impl Default for CommandStatus {
    fn default() -> Self {
        Self::Info("Ready".into())
    }
}

/// Interactive command line buffer, history, and global key router.
#[derive(Debug, Clone, Default)]
pub struct CommandBarState {
    pub buffer: String,
    pub history: Vec<String>,
    history_cursor: Option<usize>,
    pub status: CommandStatus,
    pub log_lines: Vec<String>,
}

impl CommandBarState {
    /// Create a new empty command bar state.
    pub fn new() -> Self {
        Self::default()
    }

    /// Execute the current command buffer against `app` and record feedback.
    pub fn submit(&mut self, app: &mut CoreApp) {
        let cmd = self.buffer.trim().to_string();
        if cmd.is_empty() {
            return;
        }
        self.history.push(cmd.clone());
        self.history_cursor = None;

        match app.execute(&cmd) {
            Ok(outcome) => {
                let msg = outcome.status_message;
                self.log_lines.push(format!("> {cmd}  ->  {msg}"));
                self.status = CommandStatus::Success(msg);
            }
            Err(err) => {
                let msg = err.to_string();
                self.log_lines.push(format!("> {cmd}  [ERR]  {msg}"));
                self.status = CommandStatus::Error(msg);
            }
        }
        if self.log_lines.len() > 250 {
            let excess = self.log_lines.len() - 250;
            self.log_lines.drain(..excess);
        }
        self.buffer.clear();
    }

    /// Navigate to the previous command in history.
    pub fn history_prev(&mut self) {
        if self.history.is_empty() {
            return;
        }
        let next_idx = match self.history_cursor {
            Some(idx) => idx.saturating_sub(1),
            None => self.history.len() - 1,
        };
        self.history_cursor = Some(next_idx);
        self.buffer = self.history[next_idx].clone();
    }

    /// Navigate to the next command in history (or clear at the end).
    pub fn history_next(&mut self) {
        let Some(idx) = self.history_cursor else {
            return;
        };
        if idx + 1 < self.history.len() {
            self.history_cursor = Some(idx + 1);
            self.buffer = self.history[idx + 1].clone();
        } else {
            self.history_cursor = None;
            self.buffer.clear();
        }
    }

    /// Route console keyboard input globally when no text field holds focus.
    pub fn handle_global_shortcuts(&mut self, ctx: &egui::Context, app: &mut CoreApp) {
        if ctx.egui_wants_keyboard_input() {
            return;
        }

        let events = ctx.input(|i| i.events.clone());
        for ev in events {
            match ev {
                egui::Event::Text(text) => {
                    for ch in text.chars() {
                        if ch.is_ascii_alphanumeric()
                            || matches!(ch, ' ' | '@' | '+' | '-' | '/' | '.')
                        {
                            self.buffer.push(ch);
                        }
                    }
                }
                egui::Event::Key {
                    key,
                    pressed: true,
                    modifiers,
                    ..
                } => {
                    if modifiers.ctrl && key == Key::Z {
                        if let Some(desc) = app.undo() {
                            self.status = CommandStatus::Info(format!("Undo: {desc}"));
                        }
                    } else if modifiers.ctrl && key == Key::Y {
                        if let Some(desc) = app.redo() {
                            self.status = CommandStatus::Info(format!("Redo: {desc}"));
                        }
                    } else if key == Key::Enter {
                        self.submit(app);
                    } else if key == Key::Backspace {
                        self.buffer.pop();
                    } else if key == Key::Escape {
                        if self.buffer.is_empty() {
                            let _ = app.execute("CLEAR");
                            self.status = CommandStatus::Info("Cleared selection & live".into());
                        } else {
                            self.buffer.clear();
                        }
                    } else if key == Key::Space && self.buffer.trim().is_empty() {
                        if let Some(cue) = app.go(None) {
                            self.status = CommandStatus::Success(format!("Go Cue {cue}"));
                        }
                    }
                }
                _ => {}
            }
        }
    }

    /// Render the bottom command-line bar with status indicator and quick playback buttons.
    pub fn show(&mut self, ui: &mut egui::Ui, app: &mut CoreApp) {
        ui.horizontal(|ui| {
            ui.label(
                RichText::new("CMD >")
                    .monospace()
                    .strong()
                    .color(DARK.accent),
            );

            let edit_resp = ui.add(
                egui::TextEdit::singleline(&mut self.buffer)
                    .font(egui::TextStyle::Monospace)
                    .hint_text("e.g. 1 THRU 4 AT 75 | RECORD CUE 1 TIME 2 | GO")
                    .desired_width((ui.available_width() - 360.0).max(200.0)),
            );

            if edit_resp.has_focus() {
                if ui.input(|i| i.key_pressed(Key::ArrowUp)) {
                    self.history_prev();
                } else if ui.input(|i| i.key_pressed(Key::ArrowDown)) {
                    self.history_next();
                }
            }

            if edit_resp.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                self.submit(app);
                edit_resp.request_focus();
            }

            if ui.button("Exec").clicked() {
                self.submit(app);
            }

            ui.separator();

            if ui.button("GO").clicked() {
                if let Some(cue) = app.go(None) {
                    self.status = CommandStatus::Success(format!("Go Cue {cue}"));
                }
            }
            if ui.button("BACK").clicked() {
                if let Some(cue) = app.back(None) {
                    self.status = CommandStatus::Success(format!("Back Cue {cue}"));
                }
            }
            if ui.button("PAUSE").clicked() {
                app.pause(None);
                self.status = CommandStatus::Info("Paused".into());
            }

            ui.separator();

            let (status_text, status_color) = match &self.status {
                CommandStatus::Info(s) => (s.as_str(), DARK.text_secondary),
                CommandStatus::Success(s) => (s.as_str(), DARK.success),
                CommandStatus::Error(s) => (s.as_str(), DARK.danger),
            };
            egui::Frame::new()
                .fill(DARK.bg_input)
                .stroke(Stroke::new(1.0, Color32::from_gray(45)))
                .corner_radius(4)
                .inner_margin(egui::Margin::symmetric(8, 3))
                .show(ui, |ui| {
                    ui.label(RichText::new(status_text).monospace().color(status_color));
                });
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn submits_commands_and_navigates_history() {
        let mut app = CoreApp::default();
        let mut bar = CommandBarState::new();

        bar.buffer = "1 THRU 2 AT 60".into();
        bar.submit(&mut app);
        assert!(bar.buffer.is_empty());
        assert!(matches!(bar.status, CommandStatus::Success(_)));
        assert_eq!(bar.log_lines.len(), 1);
        assert!((app.live.intensity(1).unwrap_or(0.0) - 0.6).abs() < 1e-5);

        bar.buffer = "BAD SYNTAX ???".into();
        bar.submit(&mut app);
        assert!(matches!(bar.status, CommandStatus::Error(_)));

        bar.history_prev();
        assert_eq!(bar.buffer, "BAD SYNTAX ???");
        bar.history_prev();
        assert_eq!(bar.buffer, "1 THRU 2 AT 60");
        bar.history_next();
        assert_eq!(bar.buffer, "BAD SYNTAX ???");
        bar.history_next();
        assert!(bar.buffer.is_empty());
    }
}
