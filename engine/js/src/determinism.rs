//! `--deterministic` (R3.1): the same page, run twice, observes the same clock and the same dice.
//!
//! What a page can see that differs between two runs of the same bytes: wall time (`Date`,
//! `performance.now`), entropy (`Math.random`, `crypto`), and how much work fitted inside a
//! wall-clock budget (a loaded machine cuts a drain or a load short where an idle one does not).
//! Timers were already on a virtual clock (`__now`, see the event-loop prelude). This module pins the
//! other three:
//!
//! * `Date` / `performance.now` read the virtual clock plus a per-read tick, so a busy-wait on the
//!   clock terminates, and does so after the same number of reads every run;
//! * `Math.random` and `crypto.*` draw from a stream seeded by `MANUK_SEED`;
//! * the drain and load budgets become generous *backstops* ([`DRAIN_BACKSTOP_MS`],
//!   [`LOAD_BACKSTOP_MS`]) instead of the tuned interactive ones, so load on the machine cannot move
//!   where a page is cut. Logical bounds (`MAX_TASKS_PER_DRAIN`) are unchanged and do the real work.
//!
//! * the host's time zone and locale (W3.11) are pinned to UTC / en-US ([`pin_host_environment`]), so
//!   `new Date(0).toString()` and `toLocaleString()` do not depend on `TZ` / `LANG` of the machine.
//!   `Math.sin` & co. are SpiderMonkey's bundled fdlibm (no libm), so they are already host-independent;
//!   `scripts/w311-xproc-gate.sh` holds that with a fixture.
//!
//! Not covered here (named so nobody assumes it): network record/replay.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

pub const DEFAULT_SEED: u64 = 0x4d41_4e55_4b00_0001;
/// 2026-01-01T00:00:00Z. Fixed so a stored run is not date-dependent.
pub const EPOCH_MS: u64 = 1_767_225_600_000;
pub const DRAIN_BACKSTOP_MS: u128 = 120_000;
pub const LOAD_BACKSTOP_MS: u64 = 300_000;

static FORCED: AtomicBool = AtomicBool::new(false);
static CRYPTO_STATE: AtomicU64 = AtomicU64::new(DEFAULT_SEED);

/// On when `MANUK_DETERMINISTIC` is set to anything but `""`/`0`. An env var rather than a flag
/// parameter so every binary (`manuk-mcp`, `a11y-dump`, the GUI) and every child process gets it.
pub fn enabled() -> bool {
    FORCED.load(Ordering::Relaxed)
        || std::env::var("MANUK_DETERMINISTIC")
            .map(|v| !v.is_empty() && v != "0")
            .unwrap_or(false)
}

/// The `--deterministic` flag of a binary: no env mutation, so it is safe after threads exist.
pub fn enable() {
    FORCED.store(true, Ordering::Relaxed);
}

pub fn seed() -> u64 {
    std::env::var("MANUK_SEED")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(DEFAULT_SEED)
}

/// W4.C3.b.a: 0 = the page draws from the process seed; non-zero = the page is a fork branch and
/// draws from a stream derived from (seed, this salt). Set by the host around every call on a page.
static PAGE_SALT: AtomicU64 = AtomicU64::new(0);

pub fn set_page_salt(salt: u64) {
    PAGE_SALT.store(salt, Ordering::SeqCst);
}

fn mix(mut z: u64) -> u64 {
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

/// The entropy seed for a page with `salt` (0 = the plain process seed, unchanged).
pub fn seed_for(salt: u64) -> u64 {
    if salt == 0 {
        seed()
    } else {
        mix(seed() ^ mix(salt))
    }
}

/// JS that moves a live page's `Math.random` (and the Rust `crypto` stream, via [`set_page_salt`] +
/// [`reset`]) onto the fork stream for `salt`. Run once after a fork's prefix replay, so the replay
/// itself still sees the recorded stream and stays verifiable. In place: a cached `Math.random`
/// reference moves too.
pub fn rekey_js(salt: u64) -> String {
    let s = seed_for(salt);
    format!(
        "(globalThis.__rekeyRandom&&globalThis.__rekeyRandom({},{}),0)",
        (s & 0xffff_ffff) as u32 | 1,
        (s >> 32) as u32 ^ 0x9e37_79b9
    )
}

/// FL.P1.1.a: the crypto stream position, so a realm build can put it back.
pub fn crypto_state() -> u64 {
    CRYPTO_STATE.load(Ordering::SeqCst)
}

pub fn set_crypto_state(v: u64) {
    CRYPTO_STATE.store(v, Ordering::SeqCst);
}

/// Called per page install: each page starts from the same stream position.
pub fn reset() {
    CRYPTO_STATE.store(seed_for(PAGE_SALT.load(Ordering::SeqCst)), Ordering::SeqCst);
}

/// splitmix64 over an atomic counter. Not a CSPRNG, and it must not be one: this mode trades
/// unpredictability for repeatability, and says so (`crypto` is only reached when it is on).
pub fn next_u64() -> u64 {
    let mut z = CRYPTO_STATE
        .fetch_add(0x9E37_79B9_7F4A_7C15, Ordering::SeqCst)
        .wrapping_add(0x9E37_79B9_7F4A_7C15);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

pub fn fill(buf: &mut [u8]) {
    for chunk in buf.chunks_mut(8) {
        let b = next_u64().to_le_bytes();
        chunk.copy_from_slice(&b[..chunk.len()]);
    }
}

/// Non-deterministic mode: the page's clock must not lag the timer fast-forward. The loop jumps `__now`
/// to the next due timer instead of sleeping, so a page timing a 1.2 s timer chain with `Date.now()` /
/// `performance.now()` read ~0 ms (c1_settle `date-skew`). Time becomes `start + max(real elapsed,
/// virtual `__now`)`: monotonic, equals real time when the page really waited, and never behind its timers.
pub fn skew_prelude_js() -> &'static str {
    r#"(function () {
  var D = Date, start = D.now();
  var skewed = function () { var el = D.now() - start, v = globalThis.__now || 0; return start + (v > el ? v : el); };
  var F = function Date(a, b, c, d, e, f, g) {
    if (!new.target) { return new D(skewed()).toString(); }
    if (arguments.length === 0) { return Reflect.construct(D, [skewed()], new.target); }
    return Reflect.construct(D, arguments, new.target);
  };
  F.prototype = D.prototype;
  try { Object.defineProperty(D.prototype, 'constructor', { value: F, writable: true, configurable: true }); } catch (e) {}
  F.now = function now() { return skewed(); };
  F.parse = D.parse; F.UTC = D.UTC;
  globalThis.Date = F;
})();"#
}

/// JS half. Evaluated BEFORE the event-loop prelude so the prelude's `performance` origin
/// (`t0 = Date.now()`) is taken on the logical clock too. `__now` is read lazily.
pub fn prelude_js() -> String {
    format!(
        r#"(function () {{
  var D = Date, EPOCH = {epoch}, reads = 0;
  var logical = function () {{ return (globalThis.__now || 0) + (++reads) * 0.001; }};
  var F = function Date(a, b, c, d, e, f, g) {{
    if (!new.target) {{ return new D(EPOCH + Math.floor(logical())).toString(); }}
    if (arguments.length === 0) {{ return Reflect.construct(D, [EPOCH + Math.floor(logical())], new.target); }}
    return Reflect.construct(D, arguments, new.target);
  }};
  F.prototype = D.prototype;
  try {{ Object.defineProperty(D.prototype, 'constructor', {{ value: F, writable: true, configurable: true }}); }} catch (e) {{}}
  F.now = function now() {{ return EPOCH + Math.floor(logical()); }};
  F.parse = D.parse; F.UTC = D.UTC;
  globalThis.Date = F;
  var s0 = {s0}, s1 = {s1}, s2 = {s2}, s3 = {s3};
  Object.defineProperty(globalThis, '__rekeyRandom', {{ value: function (a, b) {{ s0 = a; s1 = b; s2 = 0x85ebca6b; s3 = 0xc2b2ae35; }}, enumerable: false, configurable: true, writable: true }});
  Math.random = function random() {{
    var t = s1 << 9, r = s0 * 5; r = ((r << 7) | (r >>> 25)) * 9;
    s2 ^= s0; s3 ^= s1; s1 ^= s2; s0 ^= s3; s2 ^= t; s3 = (s3 << 11) | (s3 >>> 21);
    return ((r >>> 0) + ((s1 >>> 0) & 0x1fffff) * 4294967296) / 9007199254740992;
  }};
}})();"#,
        epoch = EPOCH_MS,
        s0 = (seed_for(PAGE_SALT.load(Ordering::SeqCst)) & 0xffff_ffff) as u32 | 1,
        s1 = (seed_for(PAGE_SALT.load(Ordering::SeqCst)) >> 32) as u32 ^ 0x9e37_79b9,
        s2 = 0x85eb_ca6b_u32,
        s3 = 0xc2b2_ae35_u32,
    )
}

#[cfg(unix)]
extern "C" {
    fn setenv(name: *const std::ffi::c_char, value: *const std::ffi::c_char, overwrite: i32)
        -> i32;
    fn tzset();
}
// The MSVC CRT has no `setenv`/`tzset`; these are its spellings.
#[cfg(not(unix))]
extern "C" {
    #[link_name = "_putenv_s"]
    fn putenv_s(name: *const std::ffi::c_char, value: *const std::ffi::c_char) -> i32;
    #[link_name = "_tzset"]
    fn tzset();
}
#[cfg(not(unix))]
unsafe fn setenv(
    name: *const std::ffi::c_char,
    value: *const std::ffi::c_char,
    _overwrite: i32,
) -> i32 {
    putenv_s(name, value)
}

/// Pin the process environment SpiderMonkey/ICU read for the default time zone and locale. Must run
/// before `JSEngine::init` (ICU caches its default locale at first use). Idempotent.
pub fn pin_host_environment() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| unsafe {
        for (k, v) in [
            (c"TZ", c"UTC"),
            (c"LC_ALL", c"en_US.UTF-8"),
            (c"LANG", c"en_US.UTF-8"),
            (c"LANGUAGE", c"en_US"),
        ] {
            setenv(k.as_ptr(), v.as_ptr(), 1);
        }
        tzset();
    });
}

/// `JS::ResetTimeZone()`: drop SpiderMonkey's cached zone so the next Date use re-reads `TZ`.
pub fn reset_js_time_zone() {
    // Itanium-mangled; no MSVC equivalent is linked, so non-unix keeps whatever zone it cached.
    #[cfg(unix)]
    {
        extern "C" {
            #[link_name = "_ZN2JS13ResetTimeZoneEv"]
            fn js_reset_time_zone();
        }
        unsafe { js_reset_time_zone() }
    }
}
