use crate::{R, system};
use std::sync::{Condvar, Mutex, mpsc};

static ACTIVE: Mutex<usize> = Mutex::new(0);
static AVAILABLE: Condvar = Condvar::new();
struct Slot;
impl Slot {
    fn take() -> Self {
        let used = ACTIVE.lock().unwrap();
        let mut used = AVAILABLE
            .wait_while(used, |v| *v >= system::threads())
            .unwrap();
        *used += 1;
        Self
    }
}
impl Drop for Slot {
    fn drop(&mut self) {
        *ACTIVE.lock().unwrap() -= 1;
        AVAILABLE.notify_one()
    }
}
pub struct Permit(Slot);

/// Non-blocking borrow of up to `max_extra` idle worker slots from the global budget.
/// Callers already occupy 1 lane on the current thread, so total active lanes never exceed `system::threads()`.
pub fn take_extra_permits(max_extra: usize) -> Vec<Permit> {
    if max_extra == 0 {
        return Vec::new();
    }
    let mut used = ACTIVE.lock().unwrap();
    let extra = max_extra.min(system::threads().saturating_sub((*used).max(1)));
    *used += extra;
    (0..extra).map(|_| Permit(Slot)).collect()
}

/// Each lane has at most one buffered result. The consumer owns the ordered stream.
pub fn ordered<T: Send>(
    count: usize,
    workspace: usize,
    task: impl Fn(usize) -> R<T> + Sync,
    mut consume: impl FnMut(usize, T) -> R<()>,
) -> R<()> {
    ordered_lanes(count, workspace, &task, &mut consume)
}

fn ordered_lanes<T: Send>(
    count: usize,
    workspace: usize,
    task: &(dyn Fn(usize) -> R<T> + Sync),
    consume: &mut dyn FnMut(usize, T) -> R<()>,
) -> R<()> {
    let (budget, lanes) = lane_budget(count, workspace);
    let buffer = usize::from(workspace.saturating_mul(lanes).saturating_mul(2) <= budget);
    if count <= 1 || (lanes == 1 && buffer == 0) {
        for i in 0..count {
            let value = {
                let _s = Slot::take();
                system::check_canceled()?;
                task(i)?
            };
            consume(i, value)?;
            crate::tick()?
        }
        return Ok(());
    }
    std::thread::scope(|scope| {
        let mut channels = vec![];
        for lane in 0..lanes {
            let (send, recv) = mpsc::sync_channel(buffer);
            channels.push(recv);
            let ctx = system::worker_context();
            scope.spawn(move || {
                ctx.run(|| {
                    for i in (lane..count).step_by(lanes) {
                        let result = {
                            let _s = Slot::take();
                            system::check_canceled().and_then(|_| task(i))
                        };
                        let failed = result.is_err();
                        if send.send(result).is_err() || failed {
                            break;
                        }
                    }
                })
            });
        }
        for i in 0..count {
            consume(
                i,
                channels[i % lanes]
                    .recv()
                    .map_err(|_| "render worker stopped")??,
            )?;
            crate::tick()?
        }
        Ok(())
    })
}

pub fn rows<T: Send>(out: &mut [T], width: usize, run: impl Fn(usize, &mut [T]) + Sync) {
    bands(out, width, &|start, data| {
        for (i, row) in data.chunks_exact_mut(width).enumerate() {
            if system::check_canceled().is_err() {
                break;
            }
            run(start + i, row)
        }
    });
}

pub fn bands<T: Send>(out: &mut [T], width: usize, visit: &(dyn Fn(usize, &mut [T]) + Sync)) {
    let height = out.len() / width;
    let lanes = if height >= 128 {
        system::threads().min(height)
    } else {
        1
    };
    if lanes == 1 {
        visit(0, out);
        return;
    }
    std::thread::scope(|scope| {
        let permits = take_extra_permits(lanes - 1);
        let strip = height.div_ceil(permits.len() + 1);
        let mut bands = out.chunks_mut(width * strip);
        let first = bands.next().unwrap();
        for (i, (band, permit)) in bands.zip(permits).enumerate() {
            let ctx = system::worker_context();
            scope.spawn(move || {
                let _slot = permit;
                ctx.run(|| visit((i + 1) * strip, band))
            });
        }
        visit(0, first);
    });
}

fn lane_budget(count: usize, workspace: usize) -> (usize, usize) {
    let threads = system::threads();
    let budget = if threads <= 2 {
        (36_000_000usize.saturating_mul(threads)).clamp(72_000_000, 288_000_000)
    } else {
        system::mem_budget_bytes().max(64_000_000usize.saturating_mul(threads))
    };
    (
        budget,
        count.min(threads).min((budget / workspace.max(1)).max(1)),
    )
}

/// Workers retain only lightweight results and take the next available index immediately.
pub fn collect<T: Send>(
    count: usize,
    workspace: usize,
    task: impl Fn(usize) -> R<T> + Sync,
) -> R<Vec<T>> {
    use std::sync::atomic::{AtomicUsize, Ordering};
    let (_, lanes) = lane_budget(count, workspace);
    let next = AtomicUsize::new(0);
    std::thread::scope(|scope| {
        let mut workers = Vec::new();
        for _ in 0..lanes {
            let ctx = system::worker_context();
            let (next, task) = (&next, &task);
            workers.push(scope.spawn(move || {
                ctx.run(|| -> R<_> {
                    let mut results = Vec::new();
                    loop {
                        let i = next.fetch_add(1, Ordering::Relaxed);
                        if i >= count {
                            break;
                        }
                        let _slot = Slot::take();
                        let result = crate::tick().and_then(|()| task(i));
                        if result.is_err() {
                            next.store(count, Ordering::Relaxed);
                        }
                        results.push((i, result?));
                    }
                    Ok(results)
                })
            }));
        }
        let mut ordered = Vec::with_capacity(count);
        for worker in workers {
            ordered.extend(worker.join().map_err(|_| "worker panicked")??);
        }
        ordered.sort_unstable_by_key(|(i, _)| *i);
        Ok(ordered.into_iter().map(|(_, value)| value).collect())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extra_permits_respect_thread_cap_and_release() {
        let _root = Slot::take();
        let extra = take_extra_permits(system::threads() + 16);
        assert!(extra.len() <= system::threads().saturating_sub(1));
        assert!(take_extra_permits(4).is_empty());
        drop(extra);
        let again = take_extra_permits(1);
        assert_eq!(again.len(), usize::from(system::threads() > 1));
    }

    #[test]
    fn ordered_preserves_order_with_nested_extra_permits() -> R<()> {
        let mut out = Vec::new();
        ordered(
            32,
            1024,
            |i| {
                let _p = take_extra_permits(4);
                Ok(i * 3)
            },
            |i, v| {
                assert_eq!(v, i * 3);
                out.push(v);
                Ok(())
            },
        )?;
        assert_eq!(out.len(), 32);
        Ok(())
    }
}
