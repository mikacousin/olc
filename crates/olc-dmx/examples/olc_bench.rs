//! Stress-testing and benchmarking tool for the Rust `olc-dmx` engine.
//!
//! Mirrors `tools/olc-bench.in` by sending live Art-Net + sACN frames over
//! loopback UDP across increasing universe counts at 44 Hz.

use std::error::Error;
use std::io::Write;
use std::net::{IpAddr, Ipv4Addr, SocketAddr, UdpSocket};
use std::time::{Duration, Instant};

use olc_dmx::{DmxEngine, Protocol, UdpArtNetOutput, UdpSacnOutput, UniverseConfig, UniverseMap};

struct BenchArgs {
    duration_secs: f64,
    max_universes: u16,
    target_hz: f64,
}

struct StepResult {
    effective_hz: f64,
    frames: u64,
    late_count: u64,
    retention_pct: f64,
    passed: bool,
}

fn parse_args() -> BenchArgs {
    let args: Vec<String> = std::env::args().collect();
    let mut duration_secs = 4.0;
    let mut max_universes = 256u16;
    let mut target_hz = 44.0;

    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--duration" => {
                if let Some(v) = args.get(i + 1).and_then(|s| s.parse::<f64>().ok()) {
                    duration_secs = v.max(0.2);
                    i += 1;
                }
            }
            "--max-universes" => {
                if let Some(v) = args.get(i + 1).and_then(|s| s.parse::<u16>().ok()) {
                    max_universes = v.max(1);
                    i += 1;
                }
            }
            "--hz" => {
                if let Some(v) = args.get(i + 1).and_then(|s| s.parse::<f64>().ok()) {
                    target_hz = v.max(1.0);
                    i += 1;
                }
            }
            _ => {}
        }
        i += 1;
    }

    BenchArgs {
        duration_secs,
        max_universes,
        target_hz,
    }
}

fn run_stress_step(
    num_universes: u16,
    duration_secs: f64,
    target_hz: f64,
) -> Result<StepResult, Box<dyn Error>> {
    let mut map = UniverseMap::new();
    for u in 0..num_universes {
        let mut cfg = UniverseConfig::new(u);
        cfg.enable(Protocol::ArtNet)?;
        if u != 0 {
            cfg.enable(Protocol::Sacn)?;
        }
        map.insert(cfg);
    }

    let loop_addr = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0);
    let sink = UdpSocket::bind(loop_addr)?;
    let sink_addr = sink.local_addr()?;

    let mut engine = DmxEngine::new(map);
    engine.add_output(Box::new(UdpSacnOutput::bind(
        loop_addr,
        "OLC Rust Bench",
        100,
        0,
        Some(sink_addr),
    )?));
    engine.add_output(Box::new(UdpArtNetOutput::bind(loop_addr, sink_addr)?));
    engine.start(target_hz)?;

    let start = Instant::now();
    let duration = Duration::from_secs_f64(duration_secs);
    while start.elapsed() < duration {
        let val = ((start.elapsed().as_secs_f64() * 10.0) as u64 % 256) as u8;
        for u in 0..num_universes {
            for ch in 0..16 {
                engine.set_channel(u, ch, val);
            }
        }
        std::thread::sleep(Duration::from_millis(20));
    }

    let stats = engine.stats().unwrap_or_default();
    engine.stop();
    drop(sink);

    let retention_pct = if target_hz > 0.0 {
        (stats.effective_hz / target_hz) * 100.0
    } else {
        0.0
    };

    Ok(StepResult {
        effective_hz: stats.effective_hz,
        frames: stats.frame_count,
        late_count: stats.late_count,
        retention_pct,
        passed: retention_pct >= 95.0,
    })
}

fn print_step_result(res: &StepResult) {
    let status = if res.passed { "PASS" } else { "FAIL" };
    println!(
        " {status} ({:.2} Hz, {:.1}% retention, {} frames, {} late)",
        res.effective_hz, res.retention_pct, res.frames, res.late_count
    );
}

fn main() -> Result<(), Box<dyn Error>> {
    let args = parse_args();
    println!("=== OLC Rust DMX Engine Benchmark (`olc-dmx`) ===");
    println!(
        "Target: {:.1} Hz | Step duration: {:.1} s | Max universes: {}",
        args.target_hz, args.duration_secs, args.max_universes
    );
    println!("{}", "-".repeat(64));

    let steps = [4u16, 8, 16, 32, 64, 128, 256, 512, 1024, 2048];
    let mut max_stable = 0u16;

    for &step in steps.iter().filter(|&&s| s <= args.max_universes) {
        print!("Testing {step:>4} universes...");
        let _ = std::io::stdout().flush();

        let res = run_stress_step(step, args.duration_secs, args.target_hz)?;
        print_step_result(&res);

        if res.passed {
            max_stable = step;
        } else {
            if max_stable > 0 {
                println!("\nRefining hardware limit in [{max_stable}, {step}]...");
                let mut low = max_stable;
                let mut high = step;
                while low + 1 < high {
                    let mid = (low + high) / 2;
                    print!("Refining {mid:>4} universes...");
                    let _ = std::io::stdout().flush();
                    let sub = run_stress_step(mid, args.duration_secs, args.target_hz)?;
                    print_step_result(&sub);
                    if sub.passed {
                        low = mid;
                        max_stable = mid;
                    } else {
                        high = mid;
                    }
                }
            }
            break;
        }
    }

    println!("{}", "-".repeat(64));
    println!("Maximum Stable Universes     : {max_stable}");
    println!(
        "Recommended Production Limit : {}",
        (f64::from(max_stable) * 0.8) as u16
    );
    Ok(())
}
