// SPDX-FileCopyrightText: 2025-2026 Imperium42 LLC
//
// SPDX-License-Identifier: MPL-2.0

//! Everything `unsafe` in the decoder, behind a safe surface:
//!
//! - [`dots`]: dot products of one row of byte weights with several vectors
//!   of byte activations, with the CPU's 8-bit dot-product instruction.
//! - [`Pool`]: worker threads that share one loop between them. A decoder step
//!   is some forty short loops in strict order, each a few microseconds long,
//!   so the workers spin while a decode runs (waking a sleeping thread costs
//!   more than the loop it would help with) and sleep between decodes.
//!
//! Rules this file keeps:
//!
//! - No input can make [`dots`] read out of bounds: the lengths are checked
//!   before the first load.
//! - A panic in a closure given to the pool, on any thread, comes back as an
//!   `Err` after every thread has left the closure. Nothing unwinds past a
//!   borrow a worker still uses.

use std::cell::{Cell, UnsafeCell};
use std::marker::PhantomData;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::thread::JoinHandle;

use anyhow::{Context, Result, bail};

/// Longest row [`dots`] takes. A product is at most `128 * 128 = 2^14`, so
/// the sum over 2^16 bytes is at most 2^30 and fits in 32 bits, as does
/// every partial sum on the way.
pub(super) const MAX_DOT_LEN: usize = 1 << 16;

/// For each of `R` weight rows and each of `K` activation vectors, the sums
/// `(row . hi, row . lo)`, all bytes read as signed. Exact integer arithmetic:
/// the result does not depend on the CPU, the thread, or how rows and vectors
/// are grouped.
///
/// Rows and vectors are grouped because the loads are most of the work: one
/// 16-byte step loads each row and each vector once and runs `2 * R * K`
/// dot-product instructions on them. Four rows with one vector cost 14
/// instructions per step where four single rows cost 20, and the `2 * R * K`
/// running sums keep the CPU's four vector units busy (the instruction takes
/// three cycles). Measured on an M5 Pro, one thread, 1 MB matrix in cache:
/// 20 us one row at a time, 7 us four at a time.
///
/// Panics when the slices differ in length or are longer than [`MAX_DOT_LEN`].
#[inline]
pub(super) fn dots<const R: usize, const K: usize>(
    rows: [&[u8]; R],
    hi: [&[u8]; K],
    lo: [&[u8]; K],
) -> [[(i32, i32); K]; R] {
    let len = rows.first().map_or(0, |row| row.len());
    assert!(len <= MAX_DOT_LEN, "row of {len} bytes");
    assert!(
        rows.iter().chain(&hi).chain(&lo).all(|x| x.len() == len),
        "activations and weights differ in length"
    );
    #[cfg(target_arch = "aarch64")]
    {
        dots_neon(rows, hi, lo)
    }
    #[cfg(not(target_arch = "aarch64"))]
    {
        dots_scalar(rows, hi, lo, 0)
    }
}

/// The same sums one byte at a time, from byte `from` on.
fn dots_scalar<const R: usize, const K: usize>(
    rows: [&[u8]; R],
    hi: [&[u8]; K],
    lo: [&[u8]; K],
    from: usize,
) -> [[(i32, i32); K]; R] {
    let signed = |byte: u8| i32::from(byte as i8);
    rows.map(|row| {
        std::array::from_fn(|k| {
            let sum = |x: &[u8]| {
                row[from..]
                    .iter()
                    .zip(&x[from..])
                    .map(|(&w, &x)| signed(w) * signed(x))
                    .sum::<i32>()
            };
            (sum(hi[k]), sum(lo[k]))
        })
    })
}

#[cfg(target_arch = "aarch64")]
#[inline]
fn dots_neon<const R: usize, const K: usize>(
    rows: [&[u8]; R],
    hi: [&[u8]; K],
    lo: [&[u8]; K],
) -> [[(i32, i32); K]; R] {
    use std::arch::aarch64::{
        int8x16_t, int32x4_t, vaddvq_s32, vdupq_n_s32, vld1q_u8, vreinterpretq_s8_u8,
    };
    /// Bytes per load.
    const BLOCK: usize = 16;

    let len = rows.first().map_or(0, |row| row.len());
    let vector_end = len - len % BLOCK;
    // SAFETY: `dots` checked that all `R + 2 * K` slices hold `len` bytes.
    // Every load reads 16 bytes at `at` with `at + 16 <= vector_end <= len`,
    // so it is in bounds; `vld1q_u8` has no alignment requirement. The
    // intrinsics need the `neon` and `dotprod` CPU features, which every
    // Apple Silicon Mac has and the `aarch64-apple-darwin` target enables at
    // compile time.
    let sums: [[(i32, i32); K]; R] = unsafe {
        let load = |bytes: &[u8], at: usize| -> int8x16_t {
            vreinterpretq_s8_u8(vld1q_u8(bytes.as_ptr().add(at)))
        };
        // `sum + a . b` in each of the four lanes: the SDOT instruction,
        // written out because its intrinsic (`vdotq_s32`) is newer than the
        // oldest Rust this crate builds with. It reads three registers and
        // writes one: no memory, stack or flags.
        let vdotq_s32 = |mut sum: int32x4_t, a: int8x16_t, b: int8x16_t| -> int32x4_t {
            std::arch::asm!(
                "sdot {sum:v}.4s, {a:v}.16b, {b:v}.16b",
                sum = inout(vreg) sum,
                a = in(vreg) a,
                b = in(vreg) b,
                options(pure, nomem, nostack, preserves_flags)
            );
            sum
        };
        let zero = vdupq_n_s32(0);
        let mut acc_hi = [[zero; K]; R];
        let mut acc_lo = [[zero; K]; R];
        let mut at = 0;
        while at < vector_end {
            let h: [int8x16_t; K] = std::array::from_fn(|k| load(hi[k], at));
            let l: [int8x16_t; K] = std::array::from_fn(|k| load(lo[k], at));
            for r in 0..R {
                let w = load(rows[r], at);
                for k in 0..K {
                    acc_hi[r][k] = vdotq_s32(acc_hi[r][k], w, h[k]);
                    acc_lo[r][k] = vdotq_s32(acc_lo[r][k], w, l[k]);
                }
            }
            at += BLOCK;
        }
        std::array::from_fn(|r| {
            std::array::from_fn(|k| (vaddvq_s32(acc_hi[r][k]), vaddvq_s32(acc_lo[r][k])))
        })
    };
    if vector_end == len {
        return sums;
    }
    let tail = dots_scalar(rows, hi, lo, vector_end);
    std::array::from_fn(|r| {
        std::array::from_fn(|k| (sums[r][k].0 + tail[r][k].0, sums[r][k].1 + tail[r][k].1))
    })
}

/// Numbers the attention reads: 32-bit floats (the tokens so far) or Float16
/// bit patterns (the audio, as Core ML hands it over).
pub(super) trait Stored: Copy + Send + Sync {
    fn to_f32(self) -> f32;

    /// Four values from `at`.
    ///
    /// # Safety
    /// `at` must be valid for reading four values.
    #[cfg(target_arch = "aarch64")]
    unsafe fn load4(at: *const Self) -> std::arch::aarch64::float32x4_t;
}

impl Stored for f32 {
    fn to_f32(self) -> f32 {
        self
    }

    #[cfg(target_arch = "aarch64")]
    #[inline(always)]
    unsafe fn load4(at: *const Self) -> std::arch::aarch64::float32x4_t {
        // SAFETY: the caller guarantees four readable values.
        unsafe { std::arch::aarch64::vld1q_f32(at) }
    }
}

impl Stored for u16 {
    fn to_f32(self) -> f32 {
        half::f16::from_bits(self).to_f32()
    }

    #[cfg(target_arch = "aarch64")]
    #[inline(always)]
    unsafe fn load4(at: *const Self) -> std::arch::aarch64::float32x4_t {
        use std::arch::aarch64::{vcvt_f32_f16, vld1_u16, vreinterpret_f16_u16};
        // SAFETY: the caller guarantees four readable values. The conversion
        // needs the `fp16` CPU feature, which every Apple Silicon Mac has and
        // the `aarch64-apple-darwin` target enables at compile time.
        unsafe { vcvt_f32_f16(vreinterpret_f16_u16(vld1_u16(at))) }
    }
}

/// Values per step of the vector loops below.
const STEP: usize = 16;

/// `out[row] = query . rows[row]`, for rows of `query.len()` values stored one
/// after another. The sums run in a fixed order (16 running sums, folded the
/// same way everywhere), so the result does not depend on the CPU.
///
/// Panics when `rows` does not hold `out.len()` rows.
pub(super) fn dot_rows<T: Stored>(query: &[f32], rows: &[T], out: &mut [f32]) {
    let len = query.len();
    assert!(
        rows.len() == len * out.len(),
        "rows and scores differ in length"
    );
    if len == 0 {
        out.fill(0.0);
        return;
    }
    for (out, row) in out.iter_mut().zip(rows.chunks_exact(len)) {
        *out = dot(query, row);
    }
}

#[inline]
fn dot<T: Stored>(query: &[f32], row: &[T]) -> f32 {
    #[cfg(target_arch = "aarch64")]
    if query.len().is_multiple_of(STEP) {
        return dot_neon(query, row);
    }
    dot_scalar(query, row)
}

/// The order `dot_neon` sums in, one value at a time.
fn dot_scalar<T: Stored>(query: &[f32], row: &[T]) -> f32 {
    let mut sums = [0f32; STEP];
    for (at, (q, value)) in query.iter().zip(row).enumerate() {
        sums[at % STEP] = q.mul_add(value.to_f32(), sums[at % STEP]);
    }
    fold(sums)
}

/// 16 running sums into one: the four vectors first, then the four lanes.
fn fold(sums: [f32; STEP]) -> f32 {
    let lane = |l: usize| (sums[l] + sums[4 + l]) + (sums[8 + l] + sums[12 + l]);
    (lane(0) + lane(1)) + (lane(2) + lane(3))
}

#[cfg(target_arch = "aarch64")]
#[inline]
fn dot_neon<T: Stored>(query: &[f32], row: &[T]) -> f32 {
    use std::arch::aarch64::{vdupq_n_f32, vfmaq_f32, vld1q_f32, vst1q_f32};
    let len = query.len().min(row.len());
    let mut sums = [0f32; STEP];
    // SAFETY: every load reads 4 values at `at + 4 * v` with
    // `at + 16 <= len`, and both slices hold at least `len` values. The
    // stores write the 16 values of `sums`.
    unsafe {
        let mut acc = [vdupq_n_f32(0.0); 4];
        let mut at = 0;
        while at + STEP <= len {
            for (v, acc) in acc.iter_mut().enumerate() {
                let q = vld1q_f32(query.as_ptr().add(at + 4 * v));
                let value = T::load4(row.as_ptr().add(at + 4 * v));
                *acc = vfmaq_f32(*acc, q, value);
            }
            at += STEP;
        }
        for (v, acc) in acc.into_iter().enumerate() {
            vst1q_f32(sums.as_mut_ptr().add(4 * v), acc);
        }
    }
    fold(sums)
}

/// `out += sum over rows of weights[row] * rows[row]`, for rows of
/// `out.len()` values stored one after another, in row order.
///
/// Panics when `rows` does not hold `weights.len()` rows.
pub(super) fn add_rows<T: Stored>(weights: &[f32], rows: &[T], out: &mut [f32]) {
    let len = out.len();
    assert!(
        rows.len() == len * weights.len(),
        "rows and weights differ in length"
    );
    if len == 0 {
        return;
    }
    for (&weight, row) in weights.iter().zip(rows.chunks_exact(len)) {
        #[cfg(target_arch = "aarch64")]
        if len % 4 == 0 {
            add_row_neon(weight, row, out);
            continue;
        }
        add_row_scalar(weight, row, out);
    }
}

fn add_row_scalar<T: Stored>(weight: f32, row: &[T], out: &mut [f32]) {
    for (out, value) in out.iter_mut().zip(row) {
        *out = weight.mul_add(value.to_f32(), *out);
    }
}

#[cfg(target_arch = "aarch64")]
#[inline]
fn add_row_neon<T: Stored>(weight: f32, row: &[T], out: &mut [f32]) {
    use std::arch::aarch64::{vdupq_n_f32, vfmaq_f32, vld1q_f32, vst1q_f32};
    let len = out.len().min(row.len());
    // SAFETY: every load and store touches 4 values at `at` with
    // `at + 4 <= len`, and both slices hold at least `len` values.
    unsafe {
        let weight = vdupq_n_f32(weight);
        let mut at = 0;
        while at + 4 <= len {
            let sum = vld1q_f32(out.as_ptr().add(at));
            let value = T::load4(row.as_ptr().add(at));
            vst1q_f32(out.as_mut_ptr().add(at), vfmaq_f32(sum, weight, value));
            at += 4;
        }
    }
}

/// How many threads a decode should use: the fastest kind of core this Mac
/// has, all of them, but no more than eight. More threads than that wait for
/// memory, not for a core: on an M5 Pro eight threads (three of them on the
/// slower kind of core) were no faster than its five fastest cores.
pub(super) fn decode_threads() -> usize {
    const MAX: usize = 8;
    let mut cores: i32 = 0;
    let mut size = std::mem::size_of::<i32>();
    // SAFETY: the name is a NUL-terminated string, `cores` is valid for the
    // `size` bytes announced, and no new value is passed in.
    let status = unsafe {
        libc::sysctlbyname(
            c"hw.perflevel0.physicalcpu".as_ptr(),
            (&raw mut cores).cast(),
            &raw mut size,
            std::ptr::null_mut(),
            0,
        )
    };
    let cores = if status == 0 && cores > 0 {
        cores as usize
    } else {
        std::thread::available_parallelism().map_or(1, |n| n.get() / 2)
    };
    cores.clamp(1, MAX)
}

/// Ask the scheduler to run this thread on the fast cores, as for work the
/// user is waiting on. Returns the class to give back to [`set_qos`].
fn set_qos(class: libc::qos_class_t) -> libc::qos_class_t {
    unsafe extern "C" {
        /// `<pthread/qos.h>`; the `libc` crate does not declare it.
        fn qos_class_self() -> libc::qos_class_t;
    }
    // SAFETY: both calls only read or change the calling thread's scheduling
    // class; a refused change leaves the thread as it was.
    unsafe {
        let before = qos_class_self();
        libc::pthread_set_qos_class_self_np(class, 0);
        before
    }
}

/// `state` bit: no job is open, workers must not enter.
const CLOSED: u64 = 1 << 31;

/// Alone on its cache lines (128 bytes on Apple Silicon): `state` is read by
/// every spinning thread and `next` is written by every working one, and a
/// write to one must not stall the readers of the other.
#[repr(align(128))]
struct Apart<T>(T);

struct Shared {
    /// Job number in the high half; [`CLOSED`] and the number of workers
    /// inside the job in the low half.
    state: Apart<AtomicU64>,
    /// Next item of the job to hand out.
    next: Apart<AtomicUsize>,
    /// The open job. Written by the caller only while the state is closed
    /// with no worker inside.
    job: UnsafeCell<Job>,
    panicked: AtomicBool,
    /// Whether a decode is running. Workers sleep on `wake` otherwise.
    awake: Mutex<bool>,
    wake: Condvar,
    spin: AtomicBool,
    quit: AtomicBool,
}

// SAFETY: every field but `job` is a synchronisation primitive. `job` is
// written by one thread (the `Pool`, which is not `Sync`) only while no worker
// can read it, and read by workers only between entering and leaving a job
// (see `Shared::enter`), so there is never a write concurrent with a read.
unsafe impl Sync for Shared {}
// SAFETY: the one field that is not `Send` is the pointer in `job`. It points
// to a `Sync` closure, so calling it from another thread is sound, and it is
// only called while `Pool::for_each` keeps the closure borrowed.
unsafe impl Send for Shared {}

struct Job {
    items: usize,
    /// The caller's closure with its lifetime erased. Valid until the job is
    /// closed, which `Pool::for_each` does before it returns or unwinds.
    run: *const (dyn Fn(usize) + Sync),
}

impl Shared {
    /// Take items until none are left. Called between entering and leaving
    /// the job, by workers, and by the caller that opened it.
    fn work(&self) {
        // SAFETY: the job is open and this thread is inside it (or opened
        // it), so nothing writes `job` now and `run` is still borrowed.
        let (items, run) = unsafe {
            let job = &*self.job.get();
            (job.items, &*job.run)
        };
        loop {
            let item = self.next.0.fetch_add(1, Ordering::Relaxed);
            if item >= items {
                return;
            }
            if catch_unwind(AssertUnwindSafe(|| run(item))).is_err() {
                self.panicked.store(true, Ordering::Relaxed);
            }
        }
    }

    /// Enter the job numbered other than `seen`, if one is open.
    fn enter(&self, seen: u64) -> Option<u64> {
        let state = self.state.0.load(Ordering::Acquire);
        let number = state >> 32;
        if state & CLOSED != 0 || number == seen {
            return None;
        }
        // Counting this worker in fails if the caller closed the job first.
        self.state
            .0
            .compare_exchange(state, state + 1, Ordering::AcqRel, Ordering::Relaxed)
            .ok()
            .map(|_| number)
    }

    fn worker(&self) {
        set_qos(libc::qos_class_t::QOS_CLASS_USER_INTERACTIVE);
        let mut seen = 0;
        while !self.quit.load(Ordering::Relaxed) {
            if !self.spin.load(Ordering::Relaxed) {
                let mut awake = self.awake.lock().unwrap_or_else(PoisonError::into_inner);
                while !*awake && !self.quit.load(Ordering::Relaxed) {
                    awake = self
                        .wake
                        .wait(awake)
                        .unwrap_or_else(PoisonError::into_inner);
                }
                continue;
            }
            match self.enter(seen) {
                Some(number) => {
                    self.work();
                    seen = number;
                    self.state.0.fetch_sub(1, Ordering::AcqRel);
                }
                None => std::hint::spin_loop(),
            }
        }
    }

    fn set_awake(&self, on: bool) {
        *self.awake.lock().unwrap_or_else(PoisonError::into_inner) = on;
        self.spin.store(on, Ordering::Relaxed);
        if on {
            self.wake.notify_all();
        }
    }
}

/// Worker threads for the loops of a decode. Use from one thread at a time
/// (it is `Send`, not `Sync`).
pub(super) struct Pool {
    shared: Arc<Shared>,
    workers: Vec<JoinHandle<()>>,
    job_number: Cell<u64>,
    /// Not `Sync`: two threads opening jobs would race on the job slot.
    _one_caller: PhantomData<Cell<()>>,
}

impl Pool {
    /// A pool that runs loops on `threads` threads: the caller's and
    /// `threads - 1` workers, asleep until [`Pool::awake`].
    pub(super) fn new(threads: usize) -> Result<Self> {
        let noop: &'static (dyn Fn(usize) + Sync) = &|_| {};
        let shared = Arc::new(Shared {
            state: Apart(AtomicU64::new(CLOSED)),
            next: Apart(AtomicUsize::new(0)),
            job: UnsafeCell::new(Job {
                items: 0,
                run: noop,
            }),
            panicked: AtomicBool::new(false),
            awake: Mutex::new(false),
            wake: Condvar::new(),
            spin: AtomicBool::new(false),
            quit: AtomicBool::new(false),
        });
        let mut pool = Self {
            shared,
            workers: Vec::new(),
            job_number: Cell::new(0),
            _one_caller: PhantomData,
        };
        for index in 1..threads {
            let shared = Arc::clone(&pool.shared);
            // On failure the pool built so far is dropped, which stops the
            // workers already started.
            let worker = std::thread::Builder::new()
                .name(format!("decoder-{index}"))
                .spawn(move || shared.worker())
                .context("start a decoder thread")?;
            pool.workers.push(worker);
        }
        Ok(pool)
    }

    /// Threads a loop runs on: the workers and the caller.
    pub(super) fn threads(&self) -> usize {
        self.workers.len() + 1
    }

    /// Keep the workers spinning, and this thread on the fast cores, until the
    /// returned guard is dropped. Without it loops still run, on the caller
    /// alone.
    pub(super) fn awake(&self) -> Awake {
        self.shared.set_awake(true);
        Awake {
            shared: Arc::clone(&self.shared),
            qos: set_qos(libc::qos_class_t::QOS_CLASS_USER_INTERACTIVE),
        }
    }

    /// Run `run(item)` for every item in `0..items`, each exactly once, on
    /// this thread and the workers. Returns when all are done. A panic in
    /// `run` becomes an error.
    pub(super) fn for_each(&self, items: usize, run: &(dyn Fn(usize) + Sync)) -> Result<()> {
        if items == 0 {
            return Ok(());
        }
        let shared = &*self.shared;
        let number = self.job_number.get() + 1;
        self.job_number.set(number);
        // SAFETY (lifetime): the erased borrow is used only by threads inside
        // this job. `Close` below waits for all of them to leave and closes
        // the job before this function returns or unwinds, so the borrow
        // outlives every use.
        let run: *const (dyn Fn(usize) + Sync) =
            unsafe { std::mem::transmute::<&(dyn Fn(usize) + Sync), _>(run) };
        // SAFETY: the state is closed with no worker inside (the previous
        // `for_each` left it so, and `&self` on a non-`Sync` pool means no
        // other call is running), so no thread reads `job` during this write.
        unsafe { *shared.job.get() = Job { items, run } };
        shared.next.0.store(0, Ordering::Relaxed);
        shared.state.0.store(number << 32, Ordering::Release);
        {
            let _close = Close { shared, number };
            shared.work();
        }
        if shared.panicked.swap(false, Ordering::Relaxed) {
            bail!("a decoder loop panicked");
        }
        Ok(())
    }

    /// Split `out` into chunks of `chunk` elements (the last may be shorter)
    /// and run `run(index, chunk)` for each, in parallel.
    pub(super) fn for_each_chunk<T: Send>(
        &self,
        out: &mut [T],
        chunk: usize,
        run: &(dyn Fn(usize, &mut [T]) + Sync),
    ) -> Result<()> {
        if chunk == 0 {
            bail!("empty chunks");
        }
        struct Start<T>(*mut T);
        // SAFETY: the pointer is only used to make disjoint `&mut [T]`, which
        // may go to other threads because `T: Send`.
        unsafe impl<T: Send> Sync for Start<T> {}
        let (start, len) = (Start(out.as_mut_ptr()), out.len());
        self.for_each(len.div_ceil(chunk), &|index| {
            let start = &start;
            let from = index * chunk;
            let to = (from + chunk).min(len);
            // SAFETY: `from < to <= len` because `index < len.div_ceil(chunk)`,
            // so the range lies inside `out`, which is mutably borrowed for
            // the whole call. `for_each` hands each index to one thread once,
            // so no two of these slices overlap or coexist for one index.
            let part = unsafe { std::slice::from_raw_parts_mut(start.0.add(from), to - from) };
            run(index, part);
        })
    }
}

impl Drop for Pool {
    fn drop(&mut self) {
        self.shared.quit.store(true, Ordering::Relaxed);
        self.shared.set_awake(true);
        for worker in self.workers.drain(..) {
            // A worker cannot panic outside `catch_unwind`; nothing to report.
            let _ = worker.join();
        }
    }
}

/// Closes a job once every worker has left it.
struct Close<'a> {
    shared: &'a Shared,
    number: u64,
}

impl Drop for Close<'_> {
    fn drop(&mut self) {
        let open = self.number << 32;
        // Succeeds only with no worker inside. Workers are never blocked
        // inside a job, so this wait is as long as their current item. It
        // reads until the count is zero and only then writes: a failed
        // compare-and-swap would still take the cache line from the workers.
        let state = &self.shared.state.0;
        loop {
            if state.load(Ordering::Relaxed) == open
                && state
                    .compare_exchange(open, open | CLOSED, Ordering::AcqRel, Ordering::Relaxed)
                    .is_ok()
            {
                return;
            }
            std::hint::spin_loop();
        }
    }
}

/// See [`Pool::awake`].
pub(in crate::transcription) struct Awake {
    shared: Arc<Shared>,
    qos: libc::qos_class_t,
}

impl Drop for Awake {
    fn drop(&mut self) {
        self.shared.set_awake(false);
        set_qos(self.qos);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bytes(len: usize, seed: u32) -> Vec<u8> {
        let mut state = seed;
        (0..len)
            .map(|_| {
                state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                (state >> 24) as u8
            })
            .collect()
    }

    #[test]
    fn dots_match_the_scalar_sums_at_every_length() {
        for len in [0, 1, 15, 16, 31, 32, 33, 64, 100, 1024, 3072] {
            let w: Vec<Vec<u8>> = (0..4).map(|i| bytes(len, 100 + i)).collect();
            let x: Vec<Vec<u8>> = (0..8).map(|i| bytes(len, 2 + i)).collect();
            let rows = [&w[0][..], &w[1], &w[2], &w[3]];
            let hi = [&x[0][..], &x[1], &x[2], &x[3]];
            let lo = [&x[4][..], &x[5], &x[6], &x[7]];
            let expected = dots_scalar(rows, hi, lo, 0);
            assert_eq!(dots(rows, hi, lo), expected, "{len}");
            // Any grouping gives the same sums.
            assert_eq!(dots([rows[2]], [hi[1]], [lo[1]]), [[expected[2][1]]]);
            assert_eq!(
                dots([rows[0], rows[3]], [hi[0], hi[2]], [lo[0], lo[2]]),
                [
                    [expected[0][0], expected[0][2]],
                    [expected[3][0], expected[3][2]]
                ]
            );
        }
    }

    #[test]
    fn dots_do_not_overflow_at_the_extremes() {
        // -128 * -128 in every position of the longest row.
        let worst = vec![0x80u8; MAX_DOT_LEN];
        let expected = (MAX_DOT_LEN as i64 * 128 * 128) as i32;
        assert_eq!(expected as i64, MAX_DOT_LEN as i64 * 128 * 128);
        assert_eq!(
            dots([&worst[..]], [&worst[..]], [&worst[..]]),
            [[(expected, expected)]]
        );
    }

    #[test]
    #[should_panic(expected = "differ in length")]
    fn dots_refuse_slices_of_different_lengths() {
        dots([&[0; 32][..]], [&[0; 32][..]], [&[0; 16][..]]);
    }

    fn floats(len: usize, seed: u32) -> Vec<f32> {
        bytes(len, seed)
            .iter()
            .map(|&byte| f32::from(byte as i8) / 37.0)
            .collect()
    }

    #[test]
    fn float_rows_match_the_scalar_order_bit_for_bit() {
        let query = floats(128, 1);
        let rows = floats(128 * 9, 2);
        let halves: Vec<u16> = rows
            .iter()
            .map(|&value| half::f16::from_f32(value).to_bits())
            .collect();
        let mut scores = [0f32; 9];
        dot_rows(&query, &rows, &mut scores);
        let mut half_scores = [0f32; 9];
        dot_rows(&query, &halves, &mut half_scores);
        for row in 0..9 {
            let at = row * 128..(row + 1) * 128;
            assert_eq!(scores[row], dot_scalar(&query, &rows[at.clone()]));
            assert_eq!(half_scores[row], dot_scalar(&query, &halves[at]));
        }
        // A plain sum agrees to rounding.
        let plain: f32 = query.iter().zip(&rows[..128]).map(|(a, b)| a * b).sum();
        assert!((scores[0] - plain).abs() < 1e-3, "{} vs {plain}", scores[0]);

        let weights = floats(9, 3);
        let mut mixed = vec![0.5f32; 128];
        add_rows(&weights, &halves, &mut mixed);
        let mut expected = vec![0.5f32; 128];
        for (&weight, row) in weights.iter().zip(halves.as_chunks::<128>().0) {
            add_row_scalar(weight, row, &mut expected);
        }
        assert_eq!(mixed, expected);
        // Lengths the vector loops do not take.
        let mut odd = [0f32; 2];
        dot_rows(&query[..7], &rows[..14], &mut odd);
        assert_eq!(odd[1], dot_scalar(&query[..7], &rows[7..14]));
        let mut out = [1f32; 7];
        add_rows(&[2.0], &rows[..7], &mut out);
        assert_eq!(out[3], 2f32.mul_add(rows[3], 1.0));
    }

    #[test]
    fn every_item_runs_exactly_once() {
        for threads in [1, 2, 5] {
            let pool = Pool::new(threads).expect("pool");
            // Asleep, then awake: both must do all the work.
            for awake in [false, true] {
                let _awake = awake.then(|| pool.awake());
                for items in [0, 1, 3, 1000] {
                    let mut seen = vec![0u32; items];
                    for _ in 0..50 {
                        pool.for_each_chunk(&mut seen, 1, &|index, slot| {
                            slot[0] += index as u32 + 1;
                        })
                        .expect("loop");
                    }
                    let expected: Vec<u32> = (0..items).map(|i| 50 * (i as u32 + 1)).collect();
                    assert_eq!(seen, expected, "{threads} threads, {items} items");
                }
            }
        }
    }

    #[test]
    fn chunks_cover_the_slice_without_overlap() {
        let pool = Pool::new(3).expect("pool");
        let _awake = pool.awake();
        let mut out = vec![0usize; 103];
        pool.for_each_chunk(&mut out, 10, &|index, part| {
            assert_eq!(part.len(), if index == 10 { 3 } else { 10 });
            part.fill(index + 1);
        })
        .expect("loop");
        let expected: Vec<usize> = (0..103).map(|i| i / 10 + 1).collect();
        assert_eq!(out, expected);
        assert!(pool.for_each_chunk(&mut out, 0, &|_, _| {}).is_err());
    }

    #[test]
    fn a_panic_in_a_loop_is_an_error_and_the_pool_still_works() {
        let pool = Pool::new(4).expect("pool");
        let _awake = pool.awake();
        let counted = AtomicUsize::new(0);
        let result = pool.for_each(100, &|item| {
            counted.fetch_add(1, Ordering::Relaxed);
            assert!(item != 37, "item 37");
        });
        assert!(result.is_err());
        assert_eq!(counted.load(Ordering::Relaxed), 100, "the rest still ran");
        pool.for_each(10, &|_| {}).expect("works again");
    }

    #[test]
    fn decode_threads_is_between_one_and_eight() {
        assert!((1..=8).contains(&decode_threads()));
    }
}
