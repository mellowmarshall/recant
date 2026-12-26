use std::sync::Mutex;
use std::thread;

#[doc = "Take work dynamically, with each input paired with its own slot in the ordered result."]
pub fn map<T: Send, R: Send>(
    items: Vec<T>,
    jobs: usize,
    prepare: impl Fn(T) -> R + Sync,
) -> Vec<R> {
    if items.len() <= 2 || jobs == 1 {
        return items.into_iter().map(prepare).collect();
    }
    let workers = jobs.min(items.len());
    let mut results = Vec::with_capacity(items.len());
    results.resize_with(items.len(), || None);
    let queue = Mutex::new(items.into_iter().zip(&mut results));
    let work = || loop {
        let next = queue.lock().expect("work queue").next();
        let Some((item, slot)) = next else { break };
        *slot = Some(prepare(item));
    };
    thread::scope(|scope| {
        for _ in 1..workers {
            if thread::Builder::new()
                .spawn_scoped(scope, recant_meter::carry(work))
                .is_err()
            {
                break;
            }
        }
        work();
    });
    results
        .into_iter()
        .map(|r| r.expect("completed input"))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::map;
    use std::collections::HashSet;
    use std::sync::{Condvar, Mutex};
    use std::thread;
    use std::time::Duration;

    #[test]
    fn small_batches_and_one_job_stay_on_the_caller() {
        let caller = thread::current().id();
        for (count, jobs) in [(0, 4), (1, 4), (2, 4), (8, 1)] {
            let threads = map(vec![(); count], jobs, |()| thread::current().id());
            assert_eq!(threads, vec![caller; count]);
        }
    }

    #[test]
    fn pool_uses_the_smaller_of_jobs_and_file_count() {
        for (count, jobs) in [(3, 8), (9, 3)] {
            let workers = count.min(jobs);
            let seen = Mutex::new(HashSet::new());
            let ready = Condvar::new();
            let inputs: Vec<_> = (0..count).collect();
            let results = map(inputs.clone(), jobs, |i| {
                let mut ids = seen.lock().unwrap();
                ids.insert(thread::current().id());
                ready.notify_all();
                let (ids, _) = ready
                    .wait_timeout_while(ids, Duration::from_secs(5), |ids| ids.len() < workers)
                    .unwrap();
                assert_eq!(ids.len(), workers);
                i
            });
            assert_eq!(results, inputs);
        }
    }
}
