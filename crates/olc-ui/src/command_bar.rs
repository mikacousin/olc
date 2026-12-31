//! Eos-style command line bar and global console keyboard shortcut routing.

use eframe::egui::{self, Color32, CornerRadius, FontId, Key, RichText, Stroke};
use olc_core::commandline::Command;
use olc_core::{
    CoreApp, HighlightKind, UpdateTarget, complete_command_for_show, compute_update_preview,
    format_channels_for_commandline, highlight_command, parse_command,
};
use olc_i18n::tr;
use olc_show::Lightshow;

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
    pub update_popover_open: bool,
    completion_base: Option<String>,
    completion_candidates: Vec<String>,
    completion_index: usize,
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

    /// Clear cached `Tab` completion cycling state.
    pub fn reset_completion(&mut self) {
        self.completion_base = None;
        self.completion_candidates.clear();
        self.completion_index = 0;
    }

    /// Remove the trailing keyword token in one step (or one char inside numbers / `LABEL` text).
    pub fn backspace_token(&mut self) {
        self.reset_completion();
        if self.buffer.is_empty() {
            return;
        }
        if self.is_label_text_mode() {
            self.buffer.pop();
            return;
        }
        let trimmed = self.buffer.trim_end();
        if trimmed.is_empty() {
            self.buffer.clear();
            return;
        }
        let last_start = trimmed.rfind(char::is_whitespace).map_or(0, |i| i + 1);
        let tail = &trimmed[last_start..];
        if tail.len() > 1 && tail.chars().all(|c| c.is_ascii_alphabetic() || c == '_') {
            self.buffer.truncate(last_start);
        } else {
            self.buffer.truncate(trimmed.len());
            self.buffer.pop();
        }
    }

    /// Synchronize the CLI buffer when the user clicks channels in Live Channels.
    pub fn sync_from_selection(&mut self, selected: &[u32]) {
        self.reset_completion();
        let trimmed = self.buffer.trim();
        let is_pure_sel =
            trimmed.is_empty() || matches!(parse_command(trimmed), Ok(Command::Select(_)));
        if !is_pure_sel {
            return;
        }
        if selected.is_empty() {
            self.buffer.clear();
        } else {
            self.buffer = format_channels_for_commandline(selected);
        }
    }

    /// Append a CLI keyword token with automatic leading/trailing spacing.
    pub fn append_token(&mut self, token: &str, trailing_space: bool) {
        self.reset_completion();
        if !self.buffer.is_empty() && !self.buffer.ends_with(char::is_whitespace) {
            self.buffer.push(' ');
        }
        self.buffer.push_str(token);
        if trailing_space {
            self.buffer.push(' ');
        }
    }

    /// Return `true` when the buffer is in free-text `LABEL` entry mode (`[ABC]`).
    pub fn is_label_text_mode(&self) -> bool {
        let upper = self.buffer.to_ascii_uppercase();
        if !upper.ends_with(' ') && upper.trim_end() == upper {
            // Still check if an earlier LABEL token already started free-text mode
            let words: Vec<&str> = upper.split_whitespace().collect();
            return words.contains(&"LABEL") && words.last().is_some_and(|&w| w != "LABEL");
        }
        upper.split_whitespace().any(|w| w == "LABEL")
    }

    /// Toggle trailing `PATCH` <-> `UNPATCH`, or append `PART` inside `CUE` commands.
    pub fn toggle_patch_keyword(&mut self) {
        let words: Vec<&str> = self.buffer.split_whitespace().collect();
        if words.iter().any(|w| w.eq_ignore_ascii_case("CUE")) {
            self.append_token("PART", true);
            return;
        }
        if let Some(&last) = words.last() {
            if last.eq_ignore_ascii_case("PATCH") {
                let prefix_len = self.buffer.trim_end().len().saturating_sub(last.len());
                self.buffer.truncate(prefix_len);
                self.buffer.push_str("UNPATCH ");
                return;
            }
            if last.eq_ignore_ascii_case("UNPATCH") {
                let prefix_len = self.buffer.trim_end().len().saturating_sub(last.len());
                self.buffer.truncate(prefix_len);
                self.buffer.push_str("PATCH ");
                return;
            }
        }
        self.append_token("PATCH", true);
    }

    /// Expand a single-key or `Shift+key` console shortcut into a CLI token.
    pub fn handle_token_key(&mut self, key: Key, shift: bool) -> bool {
        let mapped: Option<(&str, bool)> = if shift {
            match key {
                Key::Q => Some(("GOTO CUE", true)),
                Key::R => Some(("RECORD CUE", true)),
                Key::U => Some(("UPDATE CUE", true)),
                Key::A => Some(("AT FULL", false)),
                Key::O => Some(("AT OUT", false)),
                Key::H => Some(("HOME", false)),
                Key::L => Some(("LOCATE", false)),
                Key::P => Some(("PARK", true)),
                Key::D => Some(("ADDRESS", true)),
                Key::K => Some(("CHECK", true)),
                _ => None,
            }
        } else {
            if key == Key::P {
                self.toggle_patch_keyword();
                return true;
            }
            match key {
                Key::C => Some(("CHANNEL", true)),
                Key::Q => Some(("CUE", true)),
                Key::A => Some(("AT", true)),
                Key::T => Some(("THRU", true)),
                Key::G => Some(("GROUP", true)),
                Key::R => Some(("RECORD", true)),
                Key::U => Some(("UPDATE", true)),
                Key::F => Some(("FULL", false)),
                Key::O => Some(("OUT", false)),
                Key::H => Some(("HOME", false)),
                Key::L => Some(("LOCATE", false)),
                Key::I => Some(("TIME", true)),
                Key::D => Some(("DELETE", true)),
                Key::B => Some(("BLOCK", true)),
                Key::S => Some(("SEQ", true)),
                Key::E => Some(("EVEN", true)),
                Key::J => Some(("ODD", true)),
                Key::M => Some(("ALL", true)),
                Key::N => Some(("SNEAK", true)),
                Key::Y => Some(("DELAY", true)),
                Key::X => Some(("UNBLOCK", true)),
                Key::K => Some(("COLOR", true)),
                Key::W => Some(("BEAM", true)),
                _ => None,
            }
        };

        if let Some((tok, space)) = mapped {
            self.append_token(tok, space);
            true
        } else {
            false
        }
    }

    /// Cycle context-aware Eos keyword/show-ID completion on `Tab` / `Shift+Tab`.
    pub fn complete_step(&mut self, backward: bool, show: &Lightshow) -> bool {
        if self.completion_base.is_none() || self.completion_candidates.is_empty() {
            let candidates = complete_command_for_show(&self.buffer, show);
            if candidates.is_empty() {
                return false;
            }
            self.completion_base = Some(self.buffer.clone());
            self.completion_candidates = candidates;
            self.completion_index = if backward {
                self.completion_candidates.len() - 1
            } else {
                0
            };
        } else if backward {
            self.completion_index = if self.completion_index == 0 {
                self.completion_candidates.len() - 1
            } else {
                self.completion_index - 1
            };
        } else {
            self.completion_index = (self.completion_index + 1) % self.completion_candidates.len();
        }

        let Some(base) = self.completion_base.as_deref() else {
            return false;
        };
        let choice = &self.completion_candidates[self.completion_index];
        self.buffer.clear();
        self.buffer.push_str(base);
        if base.trim().is_empty() || base.ends_with(char::is_whitespace) {
            if !self.buffer.is_empty() && !self.buffer.ends_with(char::is_whitespace) {
                self.buffer.push(' ');
            }
            self.buffer.push_str(choice);
            self.buffer.push(' ');
        } else {
            let trimmed_end = self.buffer.trim_end();
            let last_start = trimmed_end
                .rfind(char::is_whitespace)
                .map_or(0, |idx| idx + 1);
            self.buffer.truncate(last_start);
            self.buffer.push_str(choice);
            self.buffer.push(' ');
        }
        true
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
                    self.reset_completion();
                    if self.is_label_text_mode() {
                        for ch in text.chars() {
                            if !ch.is_control() {
                                self.buffer.push(ch);
                            }
                        }
                    } else {
                        for ch in text.chars() {
                            match ch {
                                '0'..='9' | '.' | '@' => self.buffer.push(ch),
                                '+' | '-' | '/' => {
                                    let mut s = [0u8; 4];
                                    let tok = ch.encode_utf8(&mut s);
                                    self.append_token(tok, true);
                                }
                                _ => {}
                            }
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
                        self.reset_completion();
                        self.submit(app);
                    } else if key == Key::Backspace {
                        self.backspace_token();
                    } else if key == Key::Escape {
                        self.reset_completion();
                        if self.buffer.is_empty() {
                            let _ = app.execute("CLEAR");
                            self.status = CommandStatus::Info("Cleared selection & live".into());
                        } else {
                            self.buffer.clear();
                        }
                    } else if key == Key::Tab {
                        self.complete_step(modifiers.shift, &app.show);
                    } else if key == Key::Space {
                        self.reset_completion();
                        if self.buffer.trim().is_empty() {
                            if let Some(cue) = app.go(None) {
                                self.status = CommandStatus::Success(format!("Go Cue {cue}"));
                            }
                        } else if !self.buffer.ends_with(' ') {
                            self.buffer.push(' ');
                        }
                    } else if !modifiers.ctrl && !modifiers.alt && !self.is_label_text_mode() {
                        self.handle_token_key(key, modifiers.shift);
                    }
                }
                _ => {}
            }
        }
    }

    /// Render the bottom command-line bar with context badges, inline syntax highlighting, and quick playback.
    pub fn show(&mut self, ui: &mut egui::Ui, app: &mut CoreApp) {
        let suggestions = if self.buffer.is_empty() {
            Vec::new()
        } else {
            complete_command_for_show(&self.buffer, &app.show)
        };

        ui.horizontal(|ui| {
            let ctx_label = app.edit_context.badge_label();
            let ctx_color = if app.edit_context.is_blind() {
                DARK.selected
            } else {
                DARK.success
            };
            egui::Frame::new()
                .fill(DARK.bg_input)
                .stroke(Stroke::new(1.0, ctx_color))
                .corner_radius(4)
                .inner_margin(egui::Margin::symmetric(6, 2))
                .show(ui, |ui| {
                    ui.label(
                        RichText::new(ctx_label)
                            .monospace()
                            .small()
                            .strong()
                            .color(ctx_color),
                    );
                });

            if let Some(chk_lbl) = app.check.badge_label() {
                egui::Frame::new()
                    .fill(DARK.bg_input)
                    .stroke(Stroke::new(1.0, DARK.parked))
                    .corner_radius(4)
                    .inner_margin(egui::Margin::symmetric(6, 2))
                    .show(ui, |ui| {
                        ui.label(
                            RichText::new(chk_lbl)
                                .monospace()
                                .small()
                                .strong()
                                .color(DARK.parked),
                        );
                    });
            }

            if app.highlight {
                ui.label(
                    RichText::new("[HL]")
                        .monospace()
                        .small()
                        .strong()
                        .color(DARK.parked),
                );
            }

            ui.label(
                RichText::new("CMD >")
                    .monospace()
                    .strong()
                    .color(DARK.accent),
            );
            if self.is_label_text_mode() {
                ui.label(
                    RichText::new("[ABC]")
                        .monospace()
                        .strong()
                        .color(DARK.selected),
                );
            }

            let mut layouter = |ui: &egui::Ui, text: &dyn egui::TextBuffer, wrap_width: f32| {
                let job = build_highlighted_layout_job(text.as_str(), wrap_width);
                ui.painter().layout_job(job)
            };
            let edit_resp = ui.add(
                egui::TextEdit::singleline(&mut self.buffer)
                    .font(egui::TextStyle::Monospace)
                    .hint_text("e.g. 1 THRU 4 AT 75 | RECORD CUE 1 TIME 2 | GO")
                    .desired_width((ui.available_width() - 480.0).max(180.0))
                    .layouter(&mut layouter),
            );
            if edit_resp.changed() {
                self.reset_completion();
            }

            if edit_resp.has_focus() {
                if ui.input(|i| i.key_pressed(Key::ArrowUp)) {
                    self.history_prev();
                } else if ui.input(|i| i.key_pressed(Key::ArrowDown)) {
                    self.history_next();
                } else if ui.input(|i| i.key_pressed(Key::Tab)) {
                    self.complete_step(ui.input(|i| i.modifiers.shift), &app.show);
                }
            }

            if let Some(hint) = suggestions.first() {
                ui.label(
                    RichText::new(format!("[Tab->{hint}]"))
                        .monospace()
                        .small()
                        .color(DARK.text_muted),
                );
            }

            if edit_resp.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                self.submit(app);
                edit_resp.request_focus();
            }

            if ui.button("Exec").clicked() {
                self.submit(app);
            }

            let update_prev = compute_update_preview(app);
            if let Some(summary) = update_prev.summary_label() {
                let chip_resp = ui.add(
                    egui::Button::new(
                        RichText::new(summary)
                            .monospace()
                            .small()
                            .color(DARK.parked),
                    )
                    .corner_radius(CornerRadius::same(4)),
                );
                if chip_resp.clicked() {
                    self.update_popover_open = !self.update_popover_open;
                }
            } else {
                self.update_popover_open = false;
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

        if self.update_popover_open {
            let preview = compute_update_preview(app);
            if preview.is_ready() {
                let mut keep_open = true;
                let mut run_update: Option<&str> = None;
                egui::Window::new(tr("Update"))
                    .collapsible(false)
                    .resizable(false)
                    .anchor(egui::Align2::CENTER_BOTTOM, egui::Vec2::new(0.0, -48.0))
                    .show(ui.ctx(), |ui| {
                        let target_desc = match &preview.target {
                            Some(UpdateTarget::Cue { sequence, cue }) => {
                                format!("Sequence {sequence} · Cue {cue:.1}")
                            }
                            Some(UpdateTarget::Palette { category, number }) => {
                                format!("{category:?} Palette {number}")
                            }
                            None => tr("No pending changes").to_string(),
                        };
                        ui.label(RichText::new(target_desc).strong().color(DARK.accent));
                        ui.separator();
                        egui::ScrollArea::vertical()
                            .max_height(160.0)
                            .show(ui, |ui| {
                                for &(ch, lvl) in &preview.modified_channels {
                                    ui.label(
                                        RichText::new(format!(
                                            "Ch {ch:>3} -> {:>3.0}%",
                                            lvl * 100.0
                                        ))
                                        .monospace(),
                                    );
                                }
                                for &ch in &preview.modified_attr_channels {
                                    ui.label(
                                        RichText::new(format!("Ch {ch:>3} (attributes modified)"))
                                            .monospace()
                                            .color(DARK.text_secondary),
                                    );
                                }
                            });
                        ui.separator();
                        ui.horizontal(|ui| {
                            if ui.button(tr("Update")).clicked() {
                                run_update = Some("UPDATE");
                            }
                            if ui.button(tr("Update QOnly")).clicked() {
                                run_update = Some("UPDATE QONLY");
                            }
                            if ui.button(tr("Close")).clicked() {
                                keep_open = false;
                            }
                        });
                    });
                if let Some(cmd_str) = run_update {
                    let _ = app.execute(cmd_str);
                    keep_open = false;
                }
                self.update_popover_open = keep_open;
            } else {
                self.update_popover_open = false;
            }
        }
    }
}

fn build_highlighted_layout_job(input: &str, wrap_width: f32) -> egui::text::LayoutJob {
    let mut job = egui::text::LayoutJob::default();
    job.wrap.max_width = wrap_width;
    let font_id = FontId::monospace(13.0);
    let spans = highlight_command(input);
    let mut cursor = 0usize;
    for span in spans {
        if span.start > cursor
            && let Some(gap) = input.get(cursor..span.start)
        {
            job.append(
                gap,
                0.0,
                egui::TextFormat::simple(font_id.clone(), DARK.text_primary),
            );
        }
        if let Some(slice) = input.get(span.start..span.end) {
            let color = match span.kind {
                HighlightKind::Verb => DARK.accent,
                HighlightKind::Target => DARK.selected,
                HighlightKind::Number => DARK.tracking_up,
                HighlightKind::Modifier => Color32::from_rgb(175, 190, 210),
                HighlightKind::Operator => DARK.parked,
                HighlightKind::Text => DARK.success,
                HighlightKind::Error => DARK.danger,
            };
            job.append(slice, 0.0, egui::TextFormat::simple(font_id.clone(), color));
        }
        cursor = span.end;
    }
    if cursor < input.len()
        && let Some(tail) = input.get(cursor..)
    {
        job.append(
            tail,
            0.0,
            egui::TextFormat::simple(font_id, DARK.text_primary),
        );
    }
    job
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

    #[test]
    fn expands_single_key_and_shift_cli_token_shortcuts() {
        let mut bar = CommandBarState::new();
        bar.buffer = "1".into();
        assert!(bar.handle_token_key(Key::T, false));
        bar.buffer.push('4');
        assert!(bar.handle_token_key(Key::A, false));
        bar.buffer.push_str("75");
        assert_eq!(bar.buffer, "1 THRU 4 AT 75");

        bar.buffer.clear();
        assert!(bar.handle_token_key(Key::Q, true));
        assert_eq!(bar.buffer, "GOTO CUE ");

        bar.buffer = "1".into();
        assert!(bar.handle_token_key(Key::A, true));
        assert_eq!(bar.buffer, "1 AT FULL");

        // P toggles PATCH <-> UNPATCH, or appends PART inside CUE
        bar.buffer = "1".into();
        assert!(bar.handle_token_key(Key::P, false));
        assert_eq!(bar.buffer, "1 PATCH ");
        assert!(bar.handle_token_key(Key::P, false));
        assert_eq!(bar.buffer, "1 UNPATCH ");

        bar.buffer = "CUE 1".into();
        assert!(bar.handle_token_key(Key::P, false));
        assert_eq!(bar.buffer, "CUE 1 PART ");

        bar.buffer = "CUE 1 LABEL ".into();
        assert!(bar.is_label_text_mode());

        bar.buffer = "REC".into();
        let show = Lightshow::default();
        assert!(bar.complete_step(false, &show));
        assert_eq!(bar.buffer, "RECORD ");
        bar.reset_completion();
        assert!(bar.complete_step(false, &show));
        assert_eq!(bar.buffer, "RECORD CUE ");
        // Cycle forward to next candidate (GROUP) and backward to CUE
        assert!(bar.complete_step(false, &show));
        assert_eq!(bar.buffer, "RECORD GROUP ");
        assert!(bar.complete_step(true, &show));
        assert_eq!(bar.buffer, "RECORD CUE ");

        // Token backspace removes trailing keyword in 1 step, digits 1 char at a time
        bar.buffer = "1 THRU ".into();
        bar.backspace_token();
        assert_eq!(bar.buffer, "1 ");
        bar.backspace_token();
        assert_eq!(bar.buffer, "");

        // Live selection -> CLI buffer sync
        bar.sync_from_selection(&[1, 2, 3, 5]);
        assert_eq!(bar.buffer, "CHANNEL 1 THRU 3 + 5 ");
    }
}
