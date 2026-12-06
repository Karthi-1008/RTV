#![forbid(unsafe_code)]
//! On-device measurement harness. Runs the real `core-fs` listing path on the TV,
//! not on the host, because FUSE/NTFS latency is the thing being measured.
//!
//!   vaultline-bench <path> [iterations]

use std::path::Path;
use std::time::Instant;

use vaultline_fs::{list_sorted_mode, SortDir, SortKey};
use vaultline_vfs::{ListMode, OsFs, VirtualFs};

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let path = args
        .get(1)
        .cloned()
        .unwrap_or_else(|| "/storage/emulated/0".to_string());
    let iterations: usize = args
        .get(2)
        .and_then(|v| v.parse().ok())
        .unwrap_or(7)
        .max(1);

    let fs = OsFs;

    // Raw readdir: no sorting, no PathBuf, no formatting. This is the OS floor.
    {
        let _ = fs.list_names(Path::new(&path));
        let mut samples = Vec::with_capacity(iterations);
        let mut count = 0usize;
        for _ in 0..iterations {
            let started = Instant::now();
            match fs.list_names(Path::new(&path)) {
                Ok(entries) => {
                    count = entries.len();
                    samples.push(started.elapsed().as_secs_f64() * 1000.0);
                }
                Err(e) => {
                    eprintln!("bench failed: {e}");
                    std::process::exit(1);
                }
            }
        }
        samples.sort_by(|a, b| a.partial_cmp(b).unwrap());
        println!(
            "path={path} mode=raw-readdir entries={count} iters={iterations} min={:.1}ms median={:.1}ms max={:.1}ms",
            samples[0],
            samples[samples.len() / 2],
            samples[samples.len() - 1]
        );
    }

    for (label, mode) in [
        ("names", ListMode::NamesOnly),
        ("names+meta", ListMode::NamesAndMetadata),
    ] {
        // One untimed pass so the first-call cost (page faults, FUSE cache) does
        // not hide inside the numbers we report.
        if let Err(e) = list_sorted_mode(&fs, Path::new(&path), SortKey::Name, SortDir::Asc, mode) {
            eprintln!("bench failed: {e}");
            std::process::exit(1);
        }

        let mut samples = Vec::with_capacity(iterations);
        let mut count = 0usize;
        for _ in 0..iterations {
            let started = Instant::now();
            match list_sorted_mode(&fs, Path::new(&path), SortKey::Name, SortDir::Asc, mode) {
                Ok(entries) => {
                    count = entries.len();
                    samples.push(started.elapsed().as_secs_f64() * 1000.0);
                }
                Err(e) => {
                    eprintln!("bench failed on iteration: {e}");
                    std::process::exit(1);
                }
            }
        }

        samples.sort_by(|a, b| a.partial_cmp(b).unwrap());
        let min = samples[0];
        let max = samples[samples.len() - 1];
        let median = samples[samples.len() / 2];

        println!(
            "path={path} mode={label} entries={count} iters={iterations} min={min:.1}ms median={median:.1}ms max={max:.1}ms"
        );
    }
}
