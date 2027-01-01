//! ETC Eos `$Effect` ASCII parser converting Eos effects into [`EffectDefinition`].

use std::collections::BTreeMap;

use olc_show::{
    DistributeDirection, EffectDefinition, EffectEnvelopeMode, EffectLayer, EffectMode, EffectStep,
    WaveformType,
};

use super::eos_devices::{EosParamTable, eos_param_id_to_attr};
use super::parse_ascii_level;

#[derive(Debug, Clone)]
pub(crate) struct RawEosEffect {
    pub number: u32,
    pub label: String,
    pub eos_type: u32,
    pub scale: Option<f32>,
    pub cycle_s: Option<f32>,
    pub grouping: u32,
    pub param_ids: Vec<u32>,
    pub steps: Vec<RawEosEffectStep>,
    pub step_chans: BTreeMap<usize, Vec<u32>>,
    pub step_times_ms: Vec<f32>,
    pub data_rows: Vec<Vec<f32>>,
    pub is_absolute: bool,
    pub is_random: bool,
    pub envelope_mode: EffectEnvelopeMode,
    pub effect_type_hint: Option<String>,
}

#[derive(Debug, Clone)]
pub(crate) struct RawEosEffectStep {
    pub in_time: f32,
    pub dwell_time: f32,
    pub out_time: f32,
    pub high_level: f32,
}

impl RawEosEffect {
    pub(crate) fn new(number: u32) -> Self {
        Self {
            number,
            label: format!("Effect {number}"),
            eos_type: 1,
            scale: None,
            cycle_s: None,
            grouping: 1,
            param_ids: Vec::new(),
            steps: Vec::new(),
            step_chans: BTreeMap::new(),
            step_times_ms: Vec::new(),
            data_rows: Vec::new(),
            is_absolute: false,
            is_random: false,
            envelope_mode: EffectEnvelopeMode::FadeBySize,
            effect_type_hint: None,
        }
    }

    pub(crate) fn record_line(&mut self, upper: &str, args: &[&str]) {
        match upper {
            "$$TYPE" => {
                if let Some(v) = args.first().and_then(|s| s.parse::<u32>().ok()) {
                    self.eos_type = v;
                    if v == 4 {
                        self.is_absolute = true;
                    }
                }
            }
            "$$EFFECTTYPE" => {
                if let Some(v) = args.first() {
                    self.effect_type_hint = Some((*v).to_ascii_lowercase());
                }
            }
            "$$SCALE" | "$$EFFECTSCALE" => {
                if let Some(v) = args.first().and_then(|s| s.parse::<f32>().ok()) {
                    self.scale = Some(if v > 1.0 { v / 100.0 } else { v });
                }
            }
            "$$EFFECTCYCLE" => {
                if let Some(v) = args.first().and_then(|s| s.parse::<f32>().ok())
                    && v > 0.0
                {
                    self.cycle_s = Some(v);
                }
            }
            "$$GROUPING" => {
                if let Some(v) = args.first().and_then(|s| s.parse::<f32>().ok()) {
                    self.grouping = (v.round() as u32).max(1);
                }
            }
            "$$PARAMLIST" => {
                for a in args {
                    if let Ok(pid) = a.parse::<u32>() {
                        self.param_ids.push(pid);
                    }
                }
            }
            "$$STEP" => {
                // $$Step <idx> <step_num> <in_s> <dwell_s> <out_s> <level> ...
                if args.len() >= 6 {
                    let in_time = args[2].parse::<f32>().unwrap_or(0.0).max(0.0);
                    let dwell_time = args[3].parse::<f32>().unwrap_or(0.5).max(0.0);
                    let out_time = args[4].parse::<f32>().unwrap_or(0.0).max(0.0);
                    let high_level = parse_ascii_level(args[5]).unwrap_or(1.0);
                    self.steps.push(RawEosEffectStep {
                        in_time,
                        dwell_time,
                        out_time,
                        high_level,
                    });
                }
            }
            "$$CHANLIST" => {
                if !self.steps.is_empty() {
                    let chs: Vec<u32> = args.iter().filter_map(|s| s.parse::<u32>().ok()).collect();
                    if !chs.is_empty() {
                        self.step_chans.insert(self.steps.len(), chs);
                    }
                }
            }
            "$$STEPTIMES" => {
                if args.len() >= 3 {
                    let a = args[1].parse::<f32>().unwrap_or(0.0);
                    let b = args[2].parse::<f32>().unwrap_or(0.0);
                    if a + b > 0.0 {
                        self.step_times_ms.push(a + b);
                    }
                }
            }
            "$$DATA" => {
                let row: Vec<f32> = args
                    .iter()
                    .skip(1)
                    .filter_map(|s| s.parse::<f32>().ok())
                    .collect();
                if !row.is_empty() {
                    self.data_rows.push(row);
                }
            }
            "$$ABSOLUTE" | "$$EFFECTMODE" => {
                if upper == "$$ABSOLUTE"
                    || args
                        .first()
                        .is_some_and(|s| s.eq_ignore_ascii_case("absolute"))
                {
                    self.is_absolute = true;
                }
            }
            "$$COMMAND" => {
                if args.first() == Some(&"1562") {
                    self.is_random = true;
                }
            }
            "$$ENTRY" => {
                if let Some(code) = args.first().and_then(|s| s.parse::<u32>().ok()) {
                    self.envelope_mode = match code {
                        0 => EffectEnvelopeMode::Immediate,
                        2 => EffectEnvelopeMode::FadeByRate,
                        3 => EffectEnvelopeMode::FadeBySizeAndRate,
                        _ => EffectEnvelopeMode::FadeBySize,
                    };
                }
            }
            _ => {}
        }
    }

    pub(crate) fn into_definition(self, param_table: &EosParamTable) -> EffectDefinition {
        let cycle_from_steps = if self.step_times_ms.is_empty() {
            None
        } else {
            let sum_s: f32 = self.step_times_ms.iter().sum::<f32>() / 1000.0;
            if sum_s > 0.05 { Some(sum_s) } else { None }
        };
        let cycle_time = self.cycle_s.or(cycle_from_steps).unwrap_or(2.0).max(0.05);

        let steps: Vec<EffectStep> = self
            .steps
            .iter()
            .enumerate()
            .map(|(idx, raw_st)| {
                let mut channels = BTreeMap::new();
                if let Some(chs) = self.step_chans.get(&(idx + 1)) {
                    for &ch in chs {
                        channels.insert(ch, raw_st.high_level);
                    }
                }
                EffectStep {
                    channels,
                    device_values: BTreeMap::new(),
                    palette_refs: BTreeMap::new(),
                    in_time: raw_st.in_time,
                    dwell_time: raw_st.dwell_time,
                    out_time: raw_st.out_time,
                    label: format!("Step {}", idx + 1),
                }
            })
            .collect();

        let layers = if steps.is_empty() {
            let waveform = self.classify_waveform();
            let mode = if self.is_absolute {
                EffectMode::Absolute
            } else {
                EffectMode::Relative
            };
            let size = self.scale.unwrap_or(0.5).clamp(0.0, 1.0);
            let mut params: Vec<String> = self
                .param_ids
                .iter()
                .filter_map(|&pid| eos_param_id_to_attr(pid, param_table))
                .collect();
            if params.is_empty() {
                match self.eos_type {
                    2 => params = vec!["pan".into(), "tilt".into()],
                    3 => params = vec!["red".into(), "green".into(), "blue".into()],
                    _ => params = vec!["intensity".into()],
                }
            }
            params
                .into_iter()
                .enumerate()
                .map(|(i, parameter)| EffectLayer {
                    parameter,
                    waveform,
                    mode,
                    size,
                    phase_offset_deg: if i == 1 && self.eos_type == 2 {
                        90.0
                    } else {
                        0.0
                    },
                    freq_mult: 1.0,
                    duty_cycle: 0.5,
                    softness: 0.0,
                    low_value: None,
                    high_value: None,
                    curve_id: None,
                })
                .collect()
        } else {
            Vec::new()
        };

        EffectDefinition {
            number: self.number,
            label: self.label,
            layers,
            steps,
            single_shot: false,
            background_level: None,
            cycle_time,
            bpm: None,
            direction: DistributeDirection::Forward,
            groups: self.grouping.max(1),
            blocks: 1,
            wings: 1,
            envelope_mode: self.envelope_mode,
        }
    }

    fn classify_waveform(&self) -> WaveformType {
        if self.is_random {
            return WaveformType::Random;
        }
        if let Some(hint) = &self.effect_type_hint {
            if hint.contains("tri") {
                return WaveformType::Triangle;
            }
            if hint.contains("square") || hint.contains("pulse") {
                return WaveformType::Square;
            }
            if hint.contains("ramp") || hint.contains("saw") {
                return WaveformType::SawUp;
            }
            if hint.contains("rand") {
                return WaveformType::Random;
            }
        }
        let low = self.label.to_ascii_lowercase();
        if low.contains("alea") || low.contains("rand") {
            return WaveformType::Random;
        }
        if low.contains("ramp") || low.contains("saw") {
            if low.contains("down") || low.contains("desc") || low.contains("inv") {
                return WaveformType::SawDown;
            }
            return WaveformType::SawUp;
        }
        if low.contains("tri") {
            return WaveformType::Triangle;
        }
        if low.contains("square") || low.contains("carr") {
            return WaveformType::Square;
        }
        if self.eos_type == 3 {
            return WaveformType::Rainbow;
        }
        WaveformType::Sine
    }
}
