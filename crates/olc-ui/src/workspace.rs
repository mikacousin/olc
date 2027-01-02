//! Configurable split/tab workspaces, quick-recall Snapshots, and Console/Visualizer filtering.

use serde::{Deserialize, Serialize};

use crate::config::AppMode;

/// Built-in console and visualizer panel types.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PaneKind {
    LiveChannels,
    CueList,
    Patch,
    FixtureLibrary,
    Palettes,
    Groups,
    DeviceInspector,
    Faders,
    Curves,
    Effects,
    ColorPicker,
    DmxOutputs,
    DmxMonitor,
    Viz3D,
    Viz2D,
    Logs,
    VirtualConsole,
    TrackChannels,
    Independents,
    ChannelTime,
    Playbacks,
    History,
    Settings,
}

impl PaneKind {
    /// Human-readable tab title for this panel kind (localized via `olc-i18n`).
    pub fn label(self) -> &'static str {
        let key = match self {
            Self::LiveChannels => "Live Channels",
            Self::CueList => "Cue List",
            Self::Patch => "Patch",
            Self::FixtureLibrary => "Fixture Library",
            Self::Palettes => "Palettes & Presets",
            Self::Groups => "Groups",
            Self::DeviceInspector => "Device Inspector",
            Self::Faders => "Faders",
            Self::Curves => "Curves",
            Self::Effects => "Effects",
            Self::ColorPicker => "Color Picker",
            Self::DmxOutputs => "DMX Outputs",
            Self::DmxMonitor => "DMX Monitor",
            Self::Viz3D => "3D Visualizer",
            Self::Viz2D => "2D Plan",
            Self::Logs => "Command Log",
            Self::VirtualConsole => "Virtual Console",
            Self::TrackChannels => "Track Channels",
            Self::Independents => "Independents",
            Self::ChannelTime => "Channel Time",
            Self::Playbacks => "Playbacks",
            Self::History => "Undo History",
            Self::Settings => "Settings",
        };
        olc_i18n::tr(key)
    }

    /// Return `true` when this panel is available in `mode`.
    pub fn available_in(self, mode: AppMode) -> bool {
        match mode {
            AppMode::Console => true,
            AppMode::Visualizer => {
                matches!(
                    self,
                    Self::Viz3D | Self::Viz2D | Self::Logs | Self::Settings
                )
            }
        }
    }

    /// All panel kinds supported by `mode`.
    pub fn all_for_mode(mode: AppMode) -> Vec<Self> {
        const ALL: [PaneKind; 23] = [
            PaneKind::LiveChannels,
            PaneKind::CueList,
            PaneKind::VirtualConsole,
            PaneKind::TrackChannels,
            PaneKind::ChannelTime,
            PaneKind::Playbacks,
            PaneKind::Patch,
            PaneKind::FixtureLibrary,
            PaneKind::Palettes,
            PaneKind::Groups,
            PaneKind::DeviceInspector,
            PaneKind::Faders,
            PaneKind::Independents,
            PaneKind::Curves,
            PaneKind::Effects,
            PaneKind::ColorPicker,
            PaneKind::DmxOutputs,
            PaneKind::DmxMonitor,
            PaneKind::Viz3D,
            PaneKind::Viz2D,
            PaneKind::History,
            PaneKind::Logs,
            PaneKind::Settings,
        ];
        ALL.into_iter()
            .filter(|kind| kind.available_in(mode))
            .collect()
    }
}

/// Independent panel instance inside a workspace tab strip.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PaneInstance {
    pub id: u32,
    pub kind: PaneKind,
    pub title: String,
}

/// Split orientation between two sibling sub-trees.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SplitAxis {
    Horizontal,
    Vertical,
}

/// Recursive binary split / tabbed pane layout tree.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum SplitNode {
    Tabs {
        active: usize,
        panes: Vec<PaneInstance>,
    },
    Split {
        axis: SplitAxis,
        ratio: f32,
        first: Box<SplitNode>,
        second: Box<SplitNode>,
    },
}

impl SplitNode {
    /// Count total leaf pane instances in this subtree.
    pub fn pane_count(&self) -> usize {
        match self {
            Self::Tabs { panes, .. } => panes.len(),
            Self::Split { first, second, .. } => first.pane_count() + second.pane_count(),
        }
    }

    /// Return `true` if `pane_id` exists anywhere in this subtree.
    pub fn contains_pane(&self, pane_id: u32) -> bool {
        match self {
            Self::Tabs { panes, .. } => panes.iter().any(|p| p.id == pane_id),
            Self::Split { first, second, .. } => {
                first.contains_pane(pane_id) || second.contains_pane(pane_id)
            }
        }
    }

    /// Activate the tab containing `pane_id`.
    pub fn set_active_tab(&mut self, pane_id: u32) -> bool {
        match self {
            Self::Tabs { active, panes } => {
                if let Some(pos) = panes.iter().position(|p| p.id == pane_id) {
                    *active = pos;
                    true
                } else {
                    false
                }
            }
            Self::Split { first, second, .. } => {
                first.set_active_tab(pane_id) || second.set_active_tab(pane_id)
            }
        }
    }

    /// Add `new_pane` as a tab alongside `target_pane_id` and activate it.
    pub fn add_tab_next_to(&mut self, target_pane_id: u32, new_pane: PaneInstance) -> bool {
        match self {
            Self::Tabs { active, panes } => {
                if panes.iter().any(|p| p.id == target_pane_id) {
                    panes.push(new_pane);
                    *active = panes.len() - 1;
                    true
                } else {
                    false
                }
            }
            Self::Split { first, second, .. } => {
                first.add_tab_next_to(target_pane_id, new_pane.clone())
                    || second.add_tab_next_to(target_pane_id, new_pane)
            }
        }
    }

    /// Split the tab container holding `target_pane_id` along `axis`, placing `new_pane` second.
    pub fn split_pane(
        &mut self,
        target_pane_id: u32,
        axis: SplitAxis,
        new_pane: PaneInstance,
    ) -> bool {
        match self {
            Self::Tabs { panes, .. } if panes.iter().any(|p| p.id == target_pane_id) => {
                let existing = self.clone();
                *self = Self::Split {
                    axis,
                    ratio: 0.5,
                    first: Box::new(existing),
                    second: Box::new(Self::Tabs {
                        active: 0,
                        panes: vec![new_pane],
                    }),
                };
                true
            }
            Self::Tabs { .. } => false,
            Self::Split { first, second, .. } => {
                first.split_pane(target_pane_id, axis, new_pane.clone())
                    || second.split_pane(target_pane_id, axis, new_pane)
            }
        }
    }

    /// Remove `pane_id` from the tree, collapsing empty nodes into their sibling.
    pub fn close_pane(self, pane_id: u32) -> Option<Self> {
        match self {
            Self::Tabs {
                mut active,
                mut panes,
            } => {
                if let Some(pos) = panes.iter().position(|p| p.id == pane_id) {
                    panes.remove(pos);
                    if panes.is_empty() {
                        return None;
                    }
                    if active >= panes.len() {
                        active = panes.len() - 1;
                    }
                }
                Some(Self::Tabs { active, panes })
            }
            Self::Split {
                axis,
                ratio,
                first,
                second,
            } => {
                let left = first.close_pane(pane_id);
                let right = second.close_pane(pane_id);
                match (left, right) {
                    (Some(l), Some(r)) => Some(Self::Split {
                        axis,
                        ratio,
                        first: Box::new(l),
                        second: Box::new(r),
                    }),
                    (Some(only), None) | (None, Some(only)) => Some(only),
                    (None, None) => None,
                }
            }
        }
    }
}

/// Layout assigned to a single OS window / physical monitor.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ViewportLayout {
    pub screen_id: u8,
    pub title: String,
    pub root: SplitNode,
    pub show_cli: bool,
}

/// Whether recalling a snapshot updates only the active screen or all screens.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SnapshotScope {
    CurrentScreen,
    AllScreens,
}

/// Saved workspace snapshot recallable from the ViewBar.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WorkspaceSnapshot {
    pub index: u32,
    pub name: String,
    pub scope: SnapshotScope,
    pub mode: AppMode,
    pub viewports: Vec<ViewportLayout>,
}

/// Manages active viewports, quick-recall snapshots, and layout lock state.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WorkspaceManager {
    pub mode: AppMode,
    pub locked: bool,
    pub active_snapshot: Option<u32>,
    pub viewports: Vec<ViewportLayout>,
    pub snapshots: Vec<WorkspaceSnapshot>,
    next_pane_id: u32,
}

impl WorkspaceManager {
    /// Initialize with built-in pro presets and activate the default layout for `mode`.
    pub fn new(mode: AppMode) -> Self {
        let mut mgr = Self {
            mode,
            locked: false,
            active_snapshot: None,
            viewports: Vec::new(),
            snapshots: Vec::new(),
            next_pane_id: 1,
        };
        mgr.install_default_presets();
        let default_idx = match mode {
            AppMode::Console => 1,
            AppMode::Visualizer => 10,
        };
        mgr.recall_snapshot(default_idx, 1);
        mgr
    }

    /// Allocate a fresh [`PaneInstance`] with a unique ID.
    pub fn alloc_pane(&mut self, kind: PaneKind) -> PaneInstance {
        let id = self.next_pane_id;
        self.next_pane_id += 1;
        PaneInstance {
            id,
            kind,
            title: kind.label().to_string(),
        }
    }

    /// Toggle layout locking (prevents accidental drags/closes during live shows).
    pub fn toggle_lock(&mut self) {
        self.locked = !self.locked;
    }

    /// Open a secondary detached viewport for `kind` on the lowest unused screen ID (`2..=6`).
    pub fn add_secondary_viewport(&mut self, kind: PaneKind) -> Option<u8> {
        if !kind.available_in(self.mode) {
            return None;
        }
        let next_id = (2u8..=6).find(|id| !self.viewports.iter().any(|v| v.screen_id == *id))?;
        let pane = self.alloc_pane(kind);
        self.viewports.push(ViewportLayout {
            screen_id: next_id,
            title: format!("Screen {next_id} - {}", kind.label()),
            root: SplitNode::Tabs {
                active: 0,
                panes: vec![pane],
            },
            show_cli: false,
        });
        Some(next_id)
    }

    /// Close a secondary viewport (`screen_id >= 2`). Primary screen `1` is never removed.
    pub fn remove_secondary_viewport(&mut self, screen_id: u8) -> bool {
        if screen_id <= 1 {
            return false;
        }
        let before = self.viewports.len();
        self.viewports.retain(|v| v.screen_id != screen_id);
        self.viewports.len() != before
    }

    /// Return snapshots matching the active [`AppMode`].
    pub fn mode_snapshots(&self) -> Vec<&WorkspaceSnapshot> {
        self.snapshots
            .iter()
            .filter(|s| s.mode == self.mode)
            .collect()
    }

    /// Recall snapshot `index`, respecting `CurrentScreen` vs `AllScreens` scope.
    pub fn recall_snapshot(&mut self, index: u32, target_screen: u8) -> bool {
        let Some(snap) = self
            .snapshots
            .iter()
            .find(|s| s.index == index && s.mode == self.mode)
            .cloned()
        else {
            return false;
        };

        match snap.scope {
            SnapshotScope::AllScreens => {
                self.viewports = snap.viewports;
            }
            SnapshotScope::CurrentScreen => {
                if let Some(src) = snap
                    .viewports
                    .iter()
                    .find(|v| v.screen_id == target_screen)
                    .or_else(|| snap.viewports.first())
                    .cloned()
                {
                    if let Some(existing) = self
                        .viewports
                        .iter_mut()
                        .find(|v| v.screen_id == target_screen)
                    {
                        *existing = ViewportLayout {
                            screen_id: target_screen,
                            ..src
                        };
                    } else {
                        self.viewports.push(src);
                    }
                }
            }
        }
        self.active_snapshot = Some(index);
        true
    }

    /// Save the current viewport layout as snapshot `index`.
    pub fn record_snapshot(&mut self, index: u32, name: impl Into<String>, scope: SnapshotScope) {
        let snap = WorkspaceSnapshot {
            index,
            name: name.into(),
            scope,
            mode: self.mode,
            viewports: self.viewports.clone(),
        };
        if let Some(existing) = self
            .snapshots
            .iter_mut()
            .find(|s| s.index == index && s.mode == self.mode)
        {
            *existing = snap;
        } else {
            self.snapshots.push(snap);
            self.snapshots.sort_by_key(|s| s.index);
        }
        self.active_snapshot = Some(index);
    }

    /// Split `pane_id` in `screen_id` along `axis` with a new `kind` panel (ignored if locked).
    pub fn split_pane(
        &mut self,
        screen_id: u8,
        pane_id: u32,
        axis: SplitAxis,
        kind: PaneKind,
    ) -> bool {
        if self.locked || !kind.available_in(self.mode) {
            return false;
        }
        let new_pane = self.alloc_pane(kind);
        let Some(vp) = self.viewports.iter_mut().find(|v| v.screen_id == screen_id) else {
            return false;
        };
        vp.root.split_pane(pane_id, axis, new_pane)
    }

    /// Add a new tab of `kind` next to `pane_id` in `screen_id` (ignored if locked).
    pub fn add_tab(&mut self, screen_id: u8, pane_id: u32, kind: PaneKind) -> bool {
        if self.locked || !kind.available_in(self.mode) {
            return false;
        }
        let new_pane = self.alloc_pane(kind);
        let Some(vp) = self.viewports.iter_mut().find(|v| v.screen_id == screen_id) else {
            return false;
        };
        vp.root.add_tab_next_to(pane_id, new_pane)
    }

    /// Close `pane_id` in `screen_id` (ignored if locked or last remaining pane in viewport).
    pub fn close_pane(&mut self, screen_id: u8, pane_id: u32) -> bool {
        if self.locked {
            return false;
        }
        let Some(vp) = self.viewports.iter_mut().find(|v| v.screen_id == screen_id) else {
            return false;
        };
        if vp.root.pane_count() <= 1 {
            return false;
        }
        if let Some(updated) = vp.root.clone().close_pane(pane_id) {
            vp.root = updated;
            true
        } else {
            false
        }
    }

    fn install_default_presets(&mut self) {
        let p_live = self.alloc_pane(PaneKind::LiveChannels);
        let p_cues = self.alloc_pane(PaneKind::CueList);
        let p_logs = self.alloc_pane(PaneKind::Logs);
        let p_viz = self.alloc_pane(PaneKind::Viz3D);

        self.snapshots.push(WorkspaceSnapshot {
            index: 1,
            name: "Programming".into(),
            scope: SnapshotScope::AllScreens,
            mode: AppMode::Console,
            viewports: vec![ViewportLayout {
                screen_id: 1,
                title: "Main Console".into(),
                show_cli: true,
                root: SplitNode::Split {
                    axis: SplitAxis::Horizontal,
                    ratio: 0.62,
                    first: Box::new(SplitNode::Tabs {
                        active: 0,
                        panes: vec![p_live],
                    }),
                    second: Box::new(SplitNode::Split {
                        axis: SplitAxis::Vertical,
                        ratio: 0.65,
                        first: Box::new(SplitNode::Tabs {
                            active: 0,
                            panes: vec![p_cues],
                        }),
                        second: Box::new(SplitNode::Tabs {
                            active: 0,
                            panes: vec![p_logs, p_viz],
                        }),
                    }),
                },
            }],
        });

        let b_faders = self.alloc_pane(PaneKind::Faders);
        let b_cues = self.alloc_pane(PaneKind::CueList);
        let b_color = self.alloc_pane(PaneKind::ColorPicker);
        self.snapshots.push(WorkspaceSnapshot {
            index: 2,
            name: "Live / Busking".into(),
            scope: SnapshotScope::AllScreens,
            mode: AppMode::Console,
            viewports: vec![ViewportLayout {
                screen_id: 1,
                title: "Main Console".into(),
                show_cli: true,
                root: SplitNode::Split {
                    axis: SplitAxis::Vertical,
                    ratio: 0.55,
                    first: Box::new(SplitNode::Split {
                        axis: SplitAxis::Horizontal,
                        ratio: 0.5,
                        first: Box::new(SplitNode::Tabs {
                            active: 0,
                            panes: vec![b_cues],
                        }),
                        second: Box::new(SplitNode::Tabs {
                            active: 0,
                            panes: vec![b_color],
                        }),
                    }),
                    second: Box::new(SplitNode::Tabs {
                        active: 0,
                        panes: vec![b_faders],
                    }),
                },
            }],
        });

        let s_patch = self.alloc_pane(PaneKind::Patch);
        let s_curves = self.alloc_pane(PaneKind::Curves);
        self.snapshots.push(WorkspaceSnapshot {
            index: 3,
            name: "Patch & Setup".into(),
            scope: SnapshotScope::AllScreens,
            mode: AppMode::Console,
            viewports: vec![ViewportLayout {
                screen_id: 1,
                title: "Main Console".into(),
                show_cli: true,
                root: SplitNode::Split {
                    axis: SplitAxis::Horizontal,
                    ratio: 0.65,
                    first: Box::new(SplitNode::Tabs {
                        active: 0,
                        panes: vec![s_patch],
                    }),
                    second: Box::new(SplitNode::Tabs {
                        active: 0,
                        panes: vec![s_curves],
                    }),
                },
            }],
        });

        let v_3d = self.alloc_pane(PaneKind::Viz3D);
        let v_2d = self.alloc_pane(PaneKind::Viz2D);
        let v_logs = self.alloc_pane(PaneKind::Logs);
        self.snapshots.push(WorkspaceSnapshot {
            index: 10,
            name: "Remote Visualizer".into(),
            scope: SnapshotScope::AllScreens,
            mode: AppMode::Visualizer,
            viewports: vec![ViewportLayout {
                screen_id: 1,
                title: "Remote Visualizer".into(),
                show_cli: false,
                root: SplitNode::Tabs {
                    active: 0,
                    panes: vec![v_3d, v_2d, v_logs],
                },
            }],
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn split_add_tab_close_and_lock_behave_correctly() {
        let mut mgr = WorkspaceManager::new(AppMode::Console);
        let initial_count = mgr.viewports[0].root.pane_count();
        assert!(mgr.split_pane(1, 1, SplitAxis::Horizontal, PaneKind::Effects));
        assert_eq!(mgr.viewports[0].root.pane_count(), initial_count + 1);

        assert!(mgr.add_tab(1, 1, PaneKind::ColorPicker));
        assert_eq!(mgr.viewports[0].root.pane_count(), initial_count + 2);

        mgr.toggle_lock();
        assert!(!mgr.split_pane(1, 1, SplitAxis::Vertical, PaneKind::Patch));
        assert!(!mgr.close_pane(1, 1));

        mgr.toggle_lock();
        assert!(mgr.close_pane(1, 1));
        assert_eq!(mgr.viewports[0].root.pane_count(), initial_count + 1);
    }

    #[test]
    fn visualizer_mode_filters_console_panes_and_snapshots() {
        let mgr = WorkspaceManager::new(AppMode::Visualizer);
        assert!(!PaneKind::LiveChannels.available_in(AppMode::Visualizer));
        assert!(PaneKind::Viz3D.available_in(AppMode::Visualizer));
        assert_eq!(mgr.mode_snapshots().len(), 1);
        assert!(!mgr.viewports[0].show_cli);

        let json = serde_json::to_string(&mgr).expect("serialize workspace");
        let back: WorkspaceManager = serde_json::from_str(&json).expect("deserialize workspace");
        assert_eq!(back, mgr);
    }

    #[test]
    fn secondary_viewports_allocate_and_guard_primary_screen() {
        let mut mgr = WorkspaceManager::new(AppMode::Console);
        assert!(!mgr.remove_secondary_viewport(1));
        let s2 = mgr.add_secondary_viewport(PaneKind::Viz3D);
        assert_eq!(s2, Some(2));
        assert_eq!(mgr.viewports.len(), 2);
        assert!(mgr.remove_secondary_viewport(2));
        assert_eq!(mgr.viewports.len(), 1);
    }
}
