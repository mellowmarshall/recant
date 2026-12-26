#![cfg_attr(target_os = "none", no_std)]

/// Sum adjacent differences in a four-sample window after updating one sample.
#[inline(never)]
pub fn differences(a: i32, b: i32, c: i32, d: i32, sample: i32, slot: u32, count: u32) -> i32 {
    let mut samples = [a, b, c, d];
    samples[(slot & 3) as usize] = sample;
    let mut total = 0i32;
    let mut i = 0u32;
    while i < count.min(3) {
        let pair = &samples[i as usize..];
        total = total.wrapping_add(pair[1].wrapping_sub(pair[0]));
        i += 1;
    }
    total
}

/// Apply a signed gain to a selected tap and saturate to the configured output interval.
#[inline(never)]
pub fn scale_tap(a: i16, b: i16, gain: i32, tap: u32, lo: i16, hi: i16) -> i16 {
    let taps = [a, b, a.wrapping_add(b), a.wrapping_sub(b)];
    let value = i64::from(taps[(tap & 3) as usize]) * i64::from(gain);
    value.clamp(i64::from(lo), i64::from(hi)) as i16
}

/// Return a pixel component with a formatted error for invalid channels.
#[inline(never)]
pub fn component(red: u8, green: u8, blue: u8, alpha: u8, channel: i16) -> u8 {
    assert!(
        (channel as u16) < 4,
        "invalid channel {}",
        i64::from(channel)
    );
    let channels = [red, green, blue, alpha];
    channels[channel as u16 as usize]
}

/// Accumulate byte counts in a four-bin histogram.
#[inline(never)]
pub fn histogram(mut samples: u32, count: u32, bin: u32) -> u8 {
    let mut bins = [0u8; 4];
    let mut i = 0;
    while i < count.min(8) {
        let slot = (samples & 3) as usize;
        bins[slot] = bins[slot].wrapping_add(1);
        samples >>= 2;
        i += 1;
    }
    bins[(bin & 3) as usize]
}

/// Replace the later sample of a selected pair before reading the requested delay.
#[inline(never)]
pub fn deposit(left: i16, right: i16, sample: i16, pair: u32, read: u32) -> i16 {
    let mut delay = [left, right, right, left];
    let tail = &mut delay[(pair & 1) as usize..];
    tail[1] = sample.wrapping_add(tail[0]);
    delay[(read & 3) as usize]
}

/// Merge a short pulse into the first few ticks of a byte envelope.
#[inline(never)]
pub fn pulse(a: u8, b: u8, level: u8, count: u32) -> u32 {
    let mut ticks = [a, b, b, a, b];
    let mut i = 0;
    while i < count.min(5) {
        ticks[i as usize] = level.wrapping_sub(i as u8);
        i += 1;
    }
    u32::from(ticks[0])
        + u32::from(ticks[1])
        + u32::from(ticks[2])
        + u32::from(ticks[3])
        + u32::from(ticks[4])
}
