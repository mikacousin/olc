//! OSC address routing and feedback generation for [`CoreApp`].

use std::collections::BTreeMap;

use olc_core::CoreApp;
use olc_show::{Fader, FaderFlags, FaderType};
use serde::{Deserialize, Serialize};

use crate::osc::codec::{OscArg, OscMessage, OscPacket};

/// Custom binding mapping an OSC address pattern to an Eos CLI command string.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OscBinding {
    pub address: String,
    pub command: String,
}

/// Result of dispatching an OSC message or bundle against [`CoreApp`].
#[derive(Debug, Clone, Default, PartialEq)]
pub struct OscRouteOutcome {
    pub handled: bool,
    pub feedback: Vec<OscMessage>,
}

/// Routes standard `/olc/...` paths and custom bindings into [`CoreApp`].
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OscRouter {
    bindings: BTreeMap<String, String>,
}

impl OscRouter {
    /// Create a router with standard `/olc/...` routes and no custom bindings.
    pub fn new() -> Self {
        Self::default()
    }

    /// Register or replace a custom OSC address -> CLI command binding.
    pub fn add_binding(&mut self, address: impl Into<String>, command: impl Into<String>) {
        self.bindings.insert(address.into(), command.into());
    }

    /// Remove a custom OSC binding by address.
    pub fn remove_binding(&mut self, address: &str) -> Option<String> {
        self.bindings.remove(address)
    }

    /// Read-only view of custom OSC bindings.
    pub fn bindings(&self) -> &BTreeMap<String, String> {
        &self.bindings
    }

    /// Dispatch an [`OscPacket`] (recursively flattening bundles) onto `app`.
    pub fn dispatch_packet(&self, packet: &OscPacket, app: &mut CoreApp) -> OscRouteOutcome {
        match packet {
            OscPacket::Message(msg) => self.dispatch_message(msg, app),
            OscPacket::Bundle(bundle) => {
                let mut combined = OscRouteOutcome::default();
                for inner in &bundle.packets {
                    let sub = self.dispatch_packet(inner, app);
                    combined.handled |= sub.handled;
                    combined.feedback.extend(sub.feedback);
                }
                combined
            }
        }
    }

    /// Dispatch a single [`OscMessage`] onto `app`.
    pub fn dispatch_message(&self, msg: &OscMessage, app: &mut CoreApp) -> OscRouteOutcome {
        let momentary_press = msg.args.first().is_none_or(OscArg::as_bool);

        match msg.address.as_str() {
            "/olc/key/go" => {
                if momentary_press {
                    let cue = app.go(None);
                    let mut feedback = Vec::new();
                    if let Some(c) = cue {
                        feedback.push(OscMessage::new(
                            "/olc/status/cue",
                            vec![OscArg::Float(c as f32)],
                        ));
                    }
                    return OscRouteOutcome {
                        handled: true,
                        feedback,
                    };
                }
                OscRouteOutcome {
                    handled: true,
                    feedback: Vec::new(),
                }
            }
            "/olc/key/goback" => {
                if momentary_press {
                    let cue = app.back(None);
                    let mut feedback = Vec::new();
                    if let Some(c) = cue {
                        feedback.push(OscMessage::new(
                            "/olc/status/cue",
                            vec![OscArg::Float(c as f32)],
                        ));
                    }
                    return OscRouteOutcome {
                        handled: true,
                        feedback,
                    };
                }
                OscRouteOutcome {
                    handled: true,
                    feedback: Vec::new(),
                }
            }
            "/olc/key/pause" => {
                if momentary_press {
                    app.pause(None);
                }
                OscRouteOutcome {
                    handled: true,
                    feedback: Vec::new(),
                }
            }
            "/olc/playback/goto_cue" => {
                if let Some(cue) = msg.args.first().and_then(OscArg::as_f64) {
                    app.goto(None, cue);
                    return OscRouteOutcome {
                        handled: true,
                        feedback: vec![OscMessage::new(
                            "/olc/status/cue",
                            vec![OscArg::Float(cue as f32)],
                        )],
                    };
                }
                OscRouteOutcome::default()
            }
            "/olc/grand_master" | "/olc/gm" => {
                if let Some(lvl) = msg.args.first().and_then(OscArg::as_normalized_f32) {
                    app.set_grand_master(lvl);
                    return OscRouteOutcome {
                        handled: true,
                        feedback: vec![OscMessage::new(
                            "/olc/grand_master",
                            vec![OscArg::Float(app.show.grand_master)],
                        )],
                    };
                }
                OscRouteOutcome::default()
            }
            "/olc/clear" => {
                if momentary_press {
                    let _ = app.execute("CLEAR");
                }
                OscRouteOutcome {
                    handled: true,
                    feedback: Vec::new(),
                }
            }
            "/olc/blackout" => {
                let active = msg.args.first().is_some_and(OscArg::as_bool);
                app.set_blackout(active);
                OscRouteOutcome {
                    handled: true,
                    feedback: vec![OscMessage::new(
                        "/olc/blackout",
                        vec![OscArg::Bool(app.blackout)],
                    )],
                }
            }
            "/olc/cmd" => {
                if let Some(OscArg::String(cmd)) = msg.args.first() {
                    let _ = app.execute(cmd);
                    return OscRouteOutcome {
                        handled: true,
                        feedback: Vec::new(),
                    };
                }
                OscRouteOutcome::default()
            }
            other => {
                if let Some(ch_str) = other.strip_prefix("/olc/chan/")
                    && let Ok(ch) = ch_str.parse::<u32>()
                    && let Some(lvl) = msg.args.first().and_then(OscArg::as_normalized_f32)
                {
                    app.live.set_intensity(ch, lvl);
                    return OscRouteOutcome {
                        handled: true,
                        feedback: vec![OscMessage::new(
                            other.to_string(),
                            vec![OscArg::Float(lvl)],
                        )],
                    };
                }

                if let Some(rest) = other.strip_prefix("/olc/device/")
                    && let Some((ch_str, attr)) = rest.split_once('/')
                    && let Ok(ch) = ch_str.parse::<u32>()
                    && !attr.is_empty()
                    && let Some(val) = msg.args.first().and_then(OscArg::as_normalized_f32)
                {
                    app.live.set_attr(ch, attr, val);
                    return OscRouteOutcome {
                        handled: true,
                        feedback: vec![OscMessage::new(
                            other.to_string(),
                            vec![OscArg::Float(val)],
                        )],
                    };
                }

                if let Some(key) = other.strip_prefix("/olc/keypad/") {
                    if momentary_press {
                        return dispatch_keypad_key(key, app);
                    }
                    return OscRouteOutcome {
                        handled: true,
                        feedback: Vec::new(),
                    };
                }

                if let Some(page_str) = other.strip_prefix("/olc/page/")
                    && let Ok(page) = page_str.parse::<u16>()
                    && momentary_press
                {
                    app.show.faders.active_page = page;
                    return OscRouteOutcome {
                        handled: true,
                        feedback: vec![OscMessage::new(
                            other.to_string(),
                            vec![OscArg::Int(i32::from(page))],
                        )],
                    };
                }

                if let Some(rest) = other.strip_prefix("/olc/fader/") {
                    if let Some((page_str, slot_str)) = rest.split_once('/')
                        && let (Ok(page), Ok(slot)) =
                            (page_str.parse::<u16>(), slot_str.parse::<u16>())
                        && let Some(lvl) = msg.args.first().and_then(OscArg::as_normalized_f32)
                    {
                        set_page_fader_level(app, page, slot, lvl);
                        return OscRouteOutcome {
                            handled: true,
                            feedback: vec![OscMessage::new(
                                other.to_string(),
                                vec![OscArg::Float(lvl)],
                            )],
                        };
                    }
                    if let Ok(slot) = rest.parse::<u16>()
                        && let Some(lvl) = msg.args.first().and_then(OscArg::as_normalized_f32)
                    {
                        set_effective_fader_level(app, slot, lvl);
                        return OscRouteOutcome {
                            handled: true,
                            feedback: vec![OscMessage::new(
                                other.to_string(),
                                vec![OscArg::Float(lvl)],
                            )],
                        };
                    }
                }

                if let Some(cmd) = self.bindings.get(other) {
                    if momentary_press {
                        let _ = app.execute(cmd);
                    }
                    return OscRouteOutcome {
                        handled: true,
                        feedback: Vec::new(),
                    };
                }

                OscRouteOutcome::default()
            }
        }
    }
}

pub(crate) fn set_page_fader_level(app: &mut CoreApp, page: u16, slot: u16, level: f32) {
    let clamped = level.clamp(0.0, 1.0);
    let page_map = app.show.faders.pages.entry(page).or_default();
    if let Some(fader) = page_map.get_mut(&slot) {
        fader.level = clamped;
    } else {
        page_map.insert(
            slot,
            Fader {
                index: slot,
                fader_type: FaderType::None,
                target_id: None,
                text: format!("Fader {}", slot + 1),
                level: clamped,
                flags: FaderFlags::default(),
                ..Default::default()
            },
        );
    }
}

fn dispatch_keypad_key(key: &str, app: &mut CoreApp) -> OscRouteOutcome {
    let handled = match key.to_ascii_lowercase().as_str() {
        "go" => {
            app.go(None);
            true
        }
        "back" | "goback" => {
            app.back(None);
            true
        }
        "pause" => {
            app.pause(None);
            true
        }
        "clear" => {
            let _ = app.execute("CLEAR");
            true
        }
        "full" => {
            let _ = app.execute("AT 100");
            true
        }
        "out" => {
            let _ = app.execute("AT 0");
            true
        }
        "highlight" => {
            let _ = app.execute("HIGHLIGHT");
            true
        }
        "remdim" => {
            let _ = app.execute("REMDIM");
            true
        }
        "next" => {
            let _ = app.execute("NEXT");
            true
        }
        "last" => {
            let _ = app.execute("LAST");
            true
        }
        _ => false,
    };
    OscRouteOutcome {
        handled,
        feedback: Vec::new(),
    }
}

pub(crate) fn set_effective_fader_level(app: &mut CoreApp, slot: u16, level: f32) {
    let clamped = level.clamp(0.0, 1.0);
    if let Some(fixed) = app.show.faders.fixed_faders.get_mut(&slot) {
        fixed.level = clamped;
        return;
    }
    let page = app.show.faders.active_page;
    let page_map = app.show.faders.pages.entry(page).or_default();
    if let Some(fader) = page_map.get_mut(&slot) {
        fader.level = clamped;
    } else {
        page_map.insert(
            slot,
            Fader {
                index: slot,
                fader_type: FaderType::None,
                target_id: None,
                text: format!("Fader {}", slot + 1),
                level: clamped,
                flags: FaderFlags::default(),
                ..Default::default()
            },
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dispatches_standard_olc_routes_and_custom_bindings() {
        let mut app = CoreApp::default();
        let mut router = OscRouter::new();
        router.add_binding("/custom/flash", "1 AT FULL");

        let cmd_msg = OscMessage::new("/olc/cmd", vec![OscArg::String("1 AT 50".into())]);
        assert!(router.dispatch_message(&cmd_msg, &mut app).handled);
        assert_eq!(app.live.intensity(1), Some(0.5));

        let gm_msg = OscMessage::new("/olc/grand_master", vec![OscArg::Float(0.75)]);
        let gm_out = router.dispatch_message(&gm_msg, &mut app);
        assert!(gm_out.handled);
        assert!((app.show.grand_master - 0.75).abs() < 1e-5);
        assert_eq!(gm_out.feedback.len(), 1);

        let bo_msg = OscMessage::new("/olc/blackout", vec![OscArg::Bool(true)]);
        assert!(router.dispatch_message(&bo_msg, &mut app).handled);
        assert!(app.blackout);

        let fader_msg = OscMessage::new("/olc/fader/0", vec![OscArg::Float(0.4)]);
        assert!(router.dispatch_message(&fader_msg, &mut app).handled);
        assert!(
            (app.show
                .faders
                .get_effective(app.show.faders.active_page, 0)
                .map_or(0.0, |f| f.level)
                - 0.4)
                .abs()
                < 1e-5
        );

        let custom_msg = OscMessage::new("/custom/flash", vec![OscArg::Float(1.0)]);
        assert!(router.dispatch_message(&custom_msg, &mut app).handled);
        assert_eq!(app.live.intensity(1), Some(1.0));

        // Extended routes: /olc/chan/<n>, /olc/device/<ch>/<attr>, /olc/fader/<page>/<slot>, /olc/page/<n>, /olc/clear
        let ch_msg = OscMessage::new("/olc/chan/7", vec![OscArg::Float(0.65)]);
        assert!(router.dispatch_message(&ch_msg, &mut app).handled);
        assert_eq!(app.live.intensity(7), Some(0.65));

        let dev_msg = OscMessage::new("/olc/device/7/pan", vec![OscArg::Float(0.25)]);
        assert!(router.dispatch_message(&dev_msg, &mut app).handled);
        assert_eq!(
            app.live
                .attributes()
                .get(&7)
                .and_then(|m| m.get("pan"))
                .copied(),
            Some(0.25)
        );

        let page_fader = OscMessage::new("/olc/fader/2/3", vec![OscArg::Float(0.8)]);
        assert!(router.dispatch_message(&page_fader, &mut app).handled);
        assert!((app.show.faders.get_effective(2, 3).map_or(0.0, |f| f.level) - 0.8).abs() < 1e-5);

        let page_msg = OscMessage::new("/olc/page/2", vec![OscArg::Bool(true)]);
        assert!(router.dispatch_message(&page_msg, &mut app).handled);
        assert_eq!(app.show.faders.active_page, 2);

        let clear_msg = OscMessage::new("/olc/clear", vec![OscArg::Bool(true)]);
        assert!(router.dispatch_message(&clear_msg, &mut app).handled);
        assert!(app.live.is_empty());
    }
}
