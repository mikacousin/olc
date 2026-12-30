//! Centralized Fixture Library & GDTF importer view.

use std::collections::BTreeMap;
use std::sync::mpsc;

use eframe::egui::{self, CornerRadius, Margin, RichText, Stroke};
use olc_devices::{
    CurlHttpTransport, FixtureLibrary, GdtfShareClient, GdtfShareEntry, builtin_library,
};
use olc_files::{GdtfWheel, parse_gdtf_full_bytes};

use crate::theme::DARK;

/// Shared fixture library state (built-in definitions + imported `.gdtf` profiles).
pub struct FixtureLibraryState {
    pub library: FixtureLibrary,
    pub wheels_by_key: BTreeMap<String, Vec<GdtfWheel>>,
    pub search: String,
    pub selected_key: Option<String>,
    pub last_status: Option<String>,
    pub share_user: String,
    pub share_pass: String,
    pub share_query: String,
    pub share_entries: Vec<GdtfShareEntry>,
    share_list_rx: Option<mpsc::Receiver<Result<Vec<GdtfShareEntry>, String>>>,
    share_dl_rx: Option<mpsc::Receiver<Result<Vec<u8>, String>>>,
}

impl Default for FixtureLibraryState {
    fn default() -> Self {
        let library = builtin_library();
        let selected_key = library.all().next().map(|d| d.key());
        Self {
            library,
            wheels_by_key: BTreeMap::new(),
            search: String::new(),
            selected_key,
            last_status: None,
            share_user: String::new(),
            share_pass: String::new(),
            share_query: String::new(),
            share_entries: Vec::new(),
            share_list_rx: None,
            share_dl_rx: None,
        }
    }
}

/// Parse a `.gdtf` archive from `bytes` and register it in `state.library`.
pub fn import_gdtf_bytes_into_library(
    state: &mut FixtureLibraryState,
    bytes: &[u8],
) -> Result<String, String> {
    let parsed = parse_gdtf_full_bytes(bytes).map_err(|e| format!("Invalid GDTF: {e}"))?;
    let key = parsed.definition.key();
    let label = format!(
        "Imported {} ({} modes)",
        key,
        parsed.definition.dmx_modes.len()
    );
    if !parsed.wheels.is_empty() {
        state.wheels_by_key.insert(key.clone(), parsed.wheels);
    }
    state.library.register(parsed.definition);
    state.selected_key = Some(key);
    state.last_status = Some(label.clone());
    Ok(label)
}

/// Render the Fixture Library & GDTF manager view.
pub fn show_fixture_library(ui: &mut egui::Ui, state: &mut FixtureLibraryState) {
    // Poll background GDTF Share catalog/download jobs
    if let Some(rx) = state.share_list_rx.take() {
        match rx.try_recv() {
            Ok(Ok(entries)) => {
                state.last_status = Some(format!("GDTF Share: {} fixtures", entries.len()));
                state.share_entries = entries;
            }
            Ok(Err(err)) => {
                state.last_status = Some(format!("GDTF Share: {err}"));
            }
            Err(mpsc::TryRecvError::Empty) => {
                state.share_list_rx = Some(rx);
                ui.ctx()
                    .request_repaint_after(std::time::Duration::from_millis(80));
            }
            Err(mpsc::TryRecvError::Disconnected) => {}
        }
    }
    if let Some(rx) = state.share_dl_rx.take() {
        match rx.try_recv() {
            Ok(Ok(bytes)) => {
                if let Err(err) = import_gdtf_bytes_into_library(state, &bytes) {
                    state.last_status = Some(err);
                }
            }
            Ok(Err(err)) => {
                state.last_status = Some(format!("Download failed: {err}"));
            }
            Err(mpsc::TryRecvError::Empty) => {
                state.share_dl_rx = Some(rx);
                ui.ctx()
                    .request_repaint_after(std::time::Duration::from_millis(80));
            }
            Err(mpsc::TryRecvError::Disconnected) => {}
        }
    }

    ui.horizontal_wrapped(|ui| {
        ui.label(RichText::new("Search:").color(DARK.text_secondary));
        ui.add(
            egui::TextEdit::singleline(&mut state.search)
                .hint_text("Manufacturer or model...")
                .desired_width(200.0),
        );
        if ui.button("+ Import GDTF").clicked()
            && let Some(path) = rfd::FileDialog::new()
                .add_filter("GDTF Fixture", &["gdtf"])
                .pick_file()
        {
            match std::fs::read(&path) {
                Ok(bytes) => {
                    if let Err(err) = import_gdtf_bytes_into_library(state, &bytes) {
                        state.last_status = Some(err);
                    }
                }
                Err(err) => {
                    state.last_status = Some(format!("Read error: {err}"));
                }
            }
        }
        if let Some(status) = &state.last_status {
            ui.separator();
            ui.label(RichText::new(status).small().color(DARK.accent));
        }
    });

    ui.separator();

    let matches: Vec<(String, String, String, usize)> = state
        .library
        .search(&state.search)
        .into_iter()
        .map(|d| {
            (
                d.key(),
                d.manufacturer.clone(),
                d.model.clone(),
                d.dmx_modes.len(),
            )
        })
        .collect();

    ui.horizontal_top(|ui| {
        ui.vertical(|ui| {
            ui.set_width(240.0);
            egui::ScrollArea::vertical()
                .id_salt("fixture_lib_list")
                .max_height(460.0)
                .show(ui, |ui| {
                    for (key, mfr, model, mode_count) in &matches {
                        let selected = state.selected_key.as_deref() == Some(key.as_str());
                        let text = format!("{mfr} / {model} ({mode_count}m)");
                        if ui.selectable_label(selected, text).clicked() {
                            state.selected_key = Some(key.clone());
                        }
                    }
                });
        });

        ui.separator();

        ui.vertical(|ui| {
            let selected_def = state
                .selected_key
                .as_deref()
                .and_then(|k| k.split_once('/'))
                .and_then(|(mfr, model)| state.library.get(mfr, model));
            let Some(def) = selected_def else {
                ui.label(RichText::new("Select a fixture definition.").color(DARK.text_muted));
                return;
            };

            ui.heading(format!("{} — {}", def.manufacturer, def.model));
            ui.label(
                RichText::new(format!(
                    "Type: {:?}  |  Beam: {:.1}°  |  Built-in: {}",
                    def.fixture_type, def.default_beam_angle, def.is_builtin
                ))
                .small()
                .color(DARK.text_secondary),
            );
            ui.separator();

            for mode in &def.dmx_modes {
                egui::Frame::new()
                    .fill(DARK.bg_card)
                    .stroke(Stroke::new(1.0, DARK.border_subtle))
                    .corner_radius(CornerRadius::same(4))
                    .inner_margin(Margin::symmetric(8, 6))
                    .show(ui, |ui| {
                        ui.label(
                            RichText::new(format!("Mode: {} ({} ch)", mode.name, mode.footprint()))
                                .strong(),
                        );
                        for ch in &mode.channels {
                            ui.label(
                                RichText::new(format!(
                                    "  +{:<2}  {:?}  ({})  {:?}",
                                    ch.offset + 1,
                                    ch.channel_type,
                                    ch.label,
                                    ch.resolution
                                ))
                                .monospace()
                                .small(),
                            );
                        }
                    });
            }

            if let Some(wheels) = state.wheels_by_key.get(&def.key()) {
                ui.separator();
                ui.strong(format!("Wheels ({})", wheels.len()));
                for w in wheels {
                    ui.label(
                        RichText::new(format!("• {} ({} slots)", w.name, w.slots.len())).small(),
                    );
                }
            }
        });
    });

    ui.separator();
    egui::CollapsingHeader::new("GDTF Share Online")
        .default_open(false)
        .show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label("User:");
                ui.add(egui::TextEdit::singleline(&mut state.share_user).desired_width(120.0));
                ui.label("Password:");
                ui.add(
                    egui::TextEdit::singleline(&mut state.share_pass)
                        .password(true)
                        .desired_width(120.0),
                );
                let busy = state.share_list_rx.is_some() || state.share_dl_rx.is_some();
                if ui
                    .add_enabled(!busy, egui::Button::new("Login & Fetch Catalog"))
                    .clicked()
                {
                    let user = state.share_user.clone();
                    let pass = state.share_pass.clone();
                    let (tx, rx) = mpsc::channel();
                    state.share_list_rx = Some(rx);
                    state.last_status = Some("Connecting to gdtf-share.com...".into());
                    std::thread::spawn(move || {
                        let mut client = GdtfShareClient::default();
                        let res = client
                            .login(&user, &pass)
                            .and_then(|()| client.fetch_list())
                            .map_err(|e| e.to_string());
                        let _ = tx.send(res);
                    });
                }
                if busy {
                    ui.spinner();
                }
            });

            if !state.share_entries.is_empty() {
                ui.horizontal(|ui| {
                    ui.label("Filter:");
                    ui.add(egui::TextEdit::singleline(&mut state.share_query).desired_width(200.0));
                });
                let hits = GdtfShareClient::<CurlHttpTransport>::search(
                    &state.share_entries,
                    &state.share_query,
                );
                let mut dl_rid: Option<u64> = None;
                egui::ScrollArea::vertical()
                    .max_height(150.0)
                    .show(ui, |ui| {
                        for entry in hits.into_iter().take(40) {
                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new(format!(
                                        "{} · {} (rev {})",
                                        entry.manufacturer, entry.fixture, entry.revision
                                    ))
                                    .small(),
                                );
                                if ui.small_button("Download").clicked() {
                                    dl_rid = Some(entry.rid);
                                }
                            });
                        }
                    });
                if let Some(rid) = dl_rid {
                    let user = state.share_user.clone();
                    let pass = state.share_pass.clone();
                    let (tx, rx) = mpsc::channel();
                    state.share_dl_rx = Some(rx);
                    state.last_status = Some(format!("Downloading GDTF rid={rid}..."));
                    std::thread::spawn(move || {
                        let mut client = GdtfShareClient::default();
                        let res = if user.is_empty() {
                            client.download_gdtf(rid)
                        } else {
                            client
                                .login(&user, &pass)
                                .and_then(|()| client.download_gdtf(rid))
                        }
                        .map_err(|e| e.to_string());
                        let _ = tx.send(res);
                    });
                }
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn imports_gdtf_fixture_into_shared_library() {
        let mut state = FixtureLibraryState::default();
        let initial_len = state.library.len();
        let bytes = std::fs::read(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../test/data/sample_moving_head_gobos.gdtf"
        ))
        .expect("read gdtf");
        let msg = import_gdtf_bytes_into_library(&mut state, &bytes).expect("import gdtf");
        assert!(msg.contains("Imported"));
        assert_eq!(state.library.len(), initial_len + 1);
    }
}
