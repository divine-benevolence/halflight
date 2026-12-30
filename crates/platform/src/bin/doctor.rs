//! Shows what Halflight sees and how each display answers. Meant for bug
//! reports: it only reads, unless a level is given.
//!
//!     halflight-doctor            list displays and read them three times
//!     halflight-doctor 40         also set every display to 40 %

use halflight_core::panel::{assign_keys, Backend, KnownKeys, Raw};
use halflight_platform::Native;
use std::time::Instant;

fn main() {
    let level = std::env::args().nth(1).map(|a| match a.trim_end_matches('%').parse::<u8>() {
        Ok(l) if l <= 100 => l,
        _ => {
            eprintln!("usage: halflight-doctor [0-100]");
            std::process::exit(2);
        }
    });
    println!("halflight {} on {} {}", env!("CARGO_PKG_VERSION"), std::env::consts::OS, std::env::consts::ARCH);

    let t = Instant::now();
    let mut native = Native::default();
    let mut found = match native.enumerate() {
        Ok(f) => f,
        Err(e) => {
            eprintln!("cannot list displays: {e}");
            std::process::exit(1);
        }
    };
    assign_keys(&mut found, &mut KnownKeys::new(), &[]);
    println!("{} display(s), listed in {:?}", found.len(), t.elapsed());
    println!("turning displays off: {}", if native.can_switch() { "possible" } else { "not possible here" });

    for d in found {
        println!("\n{}\n  id      {}\n  control {}", d.name, d.key, d.method);
        let mut panel = match d.panel {
            Ok(p) => p,
            Err(why) => {
                println!("  {why}");
                continue;
            }
        };
        let mut max = 100;
        for _ in 0..3 {
            let t = Instant::now();
            match panel.read() {
                Ok(r) => {
                    max = r.max;
                    println!("  read    {} of {} ({} %) in {:?}", r.value, r.max, r.percent(), t.elapsed());
                }
                Err(e) => println!("  read    failed in {:?}: {e}", t.elapsed()),
            }
        }
        if let Some(level) = level {
            let t = Instant::now();
            let result = panel.write(Raw::from_percent(level, max));
            println!(
                "  write   {level} % in {:?}: {}",
                t.elapsed(),
                result.map_or_else(|e| e.to_string(), |()| "ok".into())
            );
            std::thread::sleep(std::time::Duration::from_millis(400));
            match panel.read() {
                Ok(r) => println!("  now     {} %", r.percent()),
                Err(e) => println!("  now     unknown: {e}"),
            }
        }
    }
}
