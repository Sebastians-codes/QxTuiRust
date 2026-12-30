//! The port's side of the timings, run as parity/oracle's `bench` is: no arguments lists the
//! scenes; a name, frames to warm up and frames to time answers
//! "p50ns p99ns meanns bytes hash allocated-per-frame".

use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::time::Instant;

struct Counting;

static ALLOCATED: AtomicU64 = AtomicU64::new(0);

// SAFETY: every call is the system allocator's, with the same arguments.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        ALLOCATED.fetch_add(layout.size() as u64, Relaxed);
        // SAFETY: the caller's promises are System's.
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        // SAFETY: as above.
        unsafe { System.dealloc(ptr, layout) }
    }
}

#[global_allocator]
static COUNTING: Counting = Counting;

/// A frame without the cursor's parking, in two parts. After bands the port parks and the C#
/// doesn't (parity/DIVERGENCES.md), so neither side's parking counts.
fn unparked(frame: &[u8]) -> (&[u8], &[u8]) {
    let end: &[u8] = b"\x1b[?2026l";
    let body = frame.strip_suffix(end);
    match body.unwrap_or(frame).strip_suffix(b"\x1b[1;1H") {
        Some(rest) => (rest, if body.is_some() { end } else { b"" }),
        None => (frame, b""),
    }
}

fn fnv(hash: u64, &b: &u8) -> u64 {
    (hash ^ u64::from(b)).wrapping_mul(0x100_0000_01b3)
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let scenes = parity::bench::scenes();
    let [name, warm, frames] = &args[..] else {
        scenes.iter().for_each(|(name, _)| println!("{name}"));
        return;
    };
    let warm: i32 = warm.parse().expect("frames to warm up");
    let frames: i32 = frames.parse().expect("frames to time");
    let build = &scenes.iter().find(|(n, _)| n == name).expect("a scene's name").1;
    let mut scene = build();
    let mut ground = parity::Ground::default();

    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    let mut bytes = 0;
    let mut times = Vec::with_capacity(frames as usize);
    for i in 0..warm {
        ground.before_scroll(scene.step(i));
    }
    let before = ALLOCATED.load(Relaxed);
    for i in 0..frames {
        let start = Instant::now();
        let wrote = scene.step(warm + i);
        times.push(start.elapsed().as_nanos() as u64);
        let scroll = ground.before_scroll(wrote).unwrap_or(0..0);
        let (body, end) = unparked(&wrote[scroll.end..]);
        for part in [&wrote[..scroll.start], body, end] {
            bytes += part.len();
            hash = part.iter().fold(hash, fnv);
        }
        let shown = scene.shown();
        bytes += shown.len();
        hash = shown.iter().fold(hash, fnv);
    }
    let allocated = ALLOCATED.load(Relaxed) - before;
    times.sort_unstable();
    let n = times.len();
    println!(
        "{} {} {} {bytes} {hash:016x} {}",
        times[n / 2],
        times[n * 99 / 100],
        times.iter().sum::<u64>() / n as u64,
        allocated / n as u64
    );
}
