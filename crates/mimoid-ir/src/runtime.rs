//! Multi-threaded work-stealing runtime primitives with zero external dependencies (ADR 0095).

use core::sync::atomic::{AtomicIsize, AtomicU64, AtomicUsize, Ordering, fence};

/// Fixed-capacity Chase-Lev work-stealing deque layout (ADR 0095).
#[repr(C)]
pub struct WorkStealingDeque {
    pub top: AtomicIsize,
    pub bottom: AtomicIsize,
    pub mask: usize,
    pub tasks: *mut u64,
}

// SAFETY: Access to `tasks` is synchronized via `top` and `bottom` atomic indices
// following the Chase-Lev work-stealing deque protocol.
unsafe impl Send for WorkStealingDeque {}
// SAFETY: Concurrent `steal` operations only read slots below `bottom` and claim
// `top` via `SeqCst` compare-exchange while the owner operates on `bottom`.
unsafe impl Sync for WorkStealingDeque {}

impl WorkStealingDeque {
    /// Allocates a new deque with capacity rounded up to a power of two (at least 2).
    #[must_use]
    pub fn new(capacity_pow2: usize) -> Self {
        let cap = capacity_pow2.max(2).next_power_of_two();
        let boxed = vec![0u64; cap].into_boxed_slice();
        let ptr = Box::into_raw(boxed) as *mut u64;
        Self {
            top: AtomicIsize::new(0),
            bottom: AtomicIsize::new(0),
            mask: cap - 1,
            tasks: ptr,
        }
    }

    /// Returns the fixed capacity of this deque.
    #[must_use]
    pub fn capacity(&self) -> usize {
        self.mask + 1
    }

    /// Pushes a task ID onto the bottom of the deque (owner thread only).
    /// Returns `false` if the ring buffer is full.
    pub fn push(&self, task: u64) -> bool {
        let b = self.bottom.load(Ordering::Relaxed);
        let t = self.top.load(Ordering::Acquire);
        if b - t > self.mask as isize {
            return false;
        }
        // SAFETY: `b` is strictly within `[t, t + cap)` so the masked slot is exclusively
        // owned by the pushing thread until `bottom` is published with `Release`.
        unsafe {
            *self.tasks.add((b as usize) & self.mask) = task;
        }
        fence(Ordering::Release);
        self.bottom.store(b + 1, Ordering::Release);
        true
    }

    /// Pops a task ID from the bottom of the deque (owner thread only).
    pub fn pop(&self) -> Option<u64> {
        let b = self.bottom.load(Ordering::Relaxed) - 1;
        self.bottom.store(b, Ordering::Relaxed);
        fence(Ordering::SeqCst);
        let t = self.top.load(Ordering::Relaxed);
        if t <= b {
            // SAFETY: `t <= b` guarantees the slot at `b` has not been stolen yet.
            let task = unsafe { *self.tasks.add((b as usize) & self.mask) };
            if t == b {
                if self
                    .top
                    .compare_exchange(t, t + 1, Ordering::SeqCst, Ordering::Relaxed)
                    .is_err()
                {
                    self.bottom.store(b + 1, Ordering::Relaxed);
                    return None;
                }
                self.bottom.store(b + 1, Ordering::Relaxed);
            }
            Some(task)
        } else {
            self.bottom.store(b + 1, Ordering::Relaxed);
            None
        }
    }

    /// Steals a task ID from the top of the deque (safe for concurrent worker threads).
    pub fn steal(&self) -> Option<u64> {
        loop {
            let t = self.top.load(Ordering::Acquire);
            fence(Ordering::SeqCst);
            let b = self.bottom.load(Ordering::Acquire);
            if t < b {
                // SAFETY: `t < b` means the slot at `t` was written before `bottom` was updated.
                let task = unsafe { *self.tasks.add((t as usize) & self.mask) };
                if self
                    .top
                    .compare_exchange(t, t + 1, Ordering::SeqCst, Ordering::Relaxed)
                    .is_ok()
                {
                    return Some(task);
                }
                core::hint::spin_loop();
            } else {
                return None;
            }
        }
    }
}

impl Drop for WorkStealingDeque {
    fn drop(&mut self) {
        if !self.tasks.is_null() {
            let cap = self.mask + 1;
            // SAFETY: `tasks` was allocated via `Box::into_raw` with length `cap`.
            unsafe {
                let slice = core::ptr::slice_from_raw_parts_mut(self.tasks, cap);
                drop(Box::from_raw(slice));
            }
            self.tasks = core::ptr::null_mut();
        }
    }
}

/// Worker pool backed by [`WorkStealingDeque`] and `std::thread::scope`.
#[derive(Debug, Clone)]
pub struct WorkStealingPool {
    num_workers: usize,
}

impl Default for WorkStealingPool {
    fn default() -> Self {
        let n = std::thread::available_parallelism()
            .map(|p| p.get())
            .unwrap_or(2);
        Self::new(n)
    }
}

impl WorkStealingPool {
    /// Creates a worker pool with at least 1 worker thread.
    #[must_use]
    pub fn new(num_workers: usize) -> Self {
        Self {
            num_workers: num_workers.max(1),
        }
    }

    /// Returns the configured worker count.
    #[must_use]
    pub fn num_workers(&self) -> usize {
        self.num_workers
    }

    /// Executes `0..task_count` in parallel using work stealing and returns all results in order.
    pub fn execute_all<F>(&self, task_count: usize, f: F) -> Vec<u64>
    where
        F: Fn(usize) -> u64 + Sync,
    {
        if task_count == 0 {
            return Vec::new();
        }
        if task_count == 1 {
            return vec![f(0)];
        }

        let workers = self.num_workers.min(task_count);
        let cap_per_worker = (task_count / workers + 2).next_power_of_two().max(16);
        let deques: Vec<WorkStealingDeque> = (0..workers)
            .map(|_| WorkStealingDeque::new(cap_per_worker))
            .collect();
        let results: Vec<AtomicU64> = (0..task_count).map(|_| AtomicU64::new(0)).collect();
        let remaining = AtomicUsize::new(task_count);

        for idx in 0..task_count {
            let pushed = deques[idx % workers].push(idx as u64);
            debug_assert!(pushed, "deque capacity must fit initial round-robin tasks");
        }

        std::thread::scope(|s| {
            for worker_id in 0..workers {
                let deques_ref = &deques;
                let results_ref = &results;
                let remaining_ref = &remaining;
                let f_ref = &f;
                s.spawn(move || {
                    loop {
                        if let Some(task_id) = deques_ref[worker_id].pop() {
                            let idx = task_id as usize;
                            let val = f_ref(idx);
                            results_ref[idx].store(val, Ordering::Release);
                            remaining_ref.fetch_sub(1, Ordering::AcqRel);
                            continue;
                        }

                        let mut stolen = None;
                        for offset in 1..workers {
                            let victim = (worker_id + offset) % workers;
                            if let Some(task_id) = deques_ref[victim].steal() {
                                stolen = Some(task_id);
                                break;
                            }
                        }

                        if let Some(task_id) = stolen {
                            let idx = task_id as usize;
                            let val = f_ref(idx);
                            results_ref[idx].store(val, Ordering::Release);
                            remaining_ref.fetch_sub(1, Ordering::AcqRel);
                            continue;
                        }

                        if remaining_ref.load(Ordering::Acquire) == 0 {
                            break;
                        }
                        std::thread::yield_now();
                    }
                });
            }
        });

        results
            .into_iter()
            .map(|slot| slot.load(Ordering::Acquire))
            .collect()
    }
}
