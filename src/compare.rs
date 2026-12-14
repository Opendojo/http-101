//! The heart of the lesson: two comparison functions behind one enum.
//!
//! `Naive` is DELIBERATELY VULNERABLE — it exits on the first mismatched byte, so its
//! running time is proportional to the length of the common prefix. That is the leak.
//!
//! `Constant` uses `subtle::ConstantTimeEq` over fixed-length buffers, so it touches the
//! same number of bytes no matter where (or whether) a mismatch occurs.

use std::hint::black_box;

use subtle::ConstantTimeEq;

/// Fixed per-byte demo cost, applied to BOTH paths. A single byte comparison is only a few
/// nanoseconds on a modern CPU — too small to see reliably on localhost. This amplifier makes
/// the step visible without changing which byte is the mismatch. The UI discloses the factor;
/// it is teaching theater, not part of any real security claim.
pub const DEMO_SPIN: u64 = 512;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Naive,
    Constant,
}

impl Mode {
    pub fn as_str(self) -> &'static str {
        match self {
            Mode::Naive => "naive",
            Mode::Constant => "constant",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "naive" => Some(Mode::Naive),
            "constant" => Some(Mode::Constant),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Outcome {
    /// Number of leading bytes compared before stopping (naive mode). This is the leak:
    /// a wrong candidate at position p compares p+1 bytes, the right one p+2.
    pub matched: usize,
}

/// One interface so the attack loop never needs to know which comparison it is driving.
pub trait Comparator {
    fn compare(&self, candidate: &[u8], secret: &[u8]) -> Outcome;
}

impl Comparator for Mode {
    fn compare(&self, candidate: &[u8], secret: &[u8]) -> Outcome {
        match self {
            Mode::Naive => naive_compare(candidate, secret),
            Mode::Constant => constant_time_compare(candidate, secret),
        }
    }
}

/// Deliberate fixed work per byte. `black_box` stops the optimizer from collapsing the loop
/// into nothing — without this, the timed loop would measure ~0 ns in both modes.
#[inline(never)]
fn demo_spin(units: u64) {
    let mut acc = 0u64;
    for i in 0..units {
        // The multiplication keeps the loop cheap but genuinely un-removable.
        acc = acc.wrapping_add(black_box(i).wrapping_mul(0x9E37_79B9_7F4A_7C15));
    }
    black_box(acc);
}

/// DELIBERATELY VULNERABLE. Byte-by-byte comparison with an early exit.
///
/// The moment `a != b` we return. A wrong candidate at position p therefore performs p
/// iterations, while the correct candidate performs p+1 — exactly the one-byte difference
/// the timing oracle looks for. This is what an unconstant-time `strcmp` does underneath.
pub fn naive_compare(candidate: &[u8], secret: &[u8]) -> Outcome {
    let mut matched = 0usize;

    // The attack always supplies one byte more than the secret length, so that even the
    // final character produces a one-byte timing difference. Bytes past the secret's end
    // compare as 0.
    for i in 0..candidate.len() {
        let a = black_box(candidate[i]);
        let b = black_box(if i < secret.len() { secret[i] } else { 0 });

        // Visible-cost amplifier, identical work for every compared byte.
        demo_spin(DEMO_SPIN);

        if a != b {
            // EARLY EXIT — this is the side channel. Timing ≈ matched bytes.
            return Outcome { matched: i };
        }
        matched += 1;
    }

    Outcome { matched }
}

/// Secure comparison. `ct_eq` reads every byte of the fixed-length buffer; the time does not
/// depend on where a difference occurs (or on whether there is one).
pub fn constant_time_compare(candidate: &[u8], secret: &[u8]) -> Outcome {
    // Fixed-length buffers: pad the secret to the candidate's length (the attack always
    // supplies L+1 bytes). Every comparison touches the same number of bytes regardless of
    // where a difference occurs, so the trace is flat.
    let mut padded_secret = vec![0u8; candidate.len()];
    let n = secret.len().min(candidate.len());
    padded_secret[..n].copy_from_slice(&secret[..n]);

    // The result is deliberately discarded: only the work matters for this lesson.
    black_box(bool::from(
        black_box(candidate).ct_eq(black_box(padded_secret.as_slice())),
    ));

    // Same amplifier as the naive path, but a fixed count independent of mismatch position.
    demo_spin(DEMO_SPIN * candidate.len() as u64);

    Outcome {
        matched: secret.len().min(candidate.len()),
    }
}
