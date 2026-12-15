//! A single pending value and a bounded wake-up. Producers never wait for the consumer's I/O.
use std::sync::{mpsc, Arc, Mutex};

pub struct Latest<T> {
    slot: Arc<Mutex<Option<T>>>,
    wake: mpsc::SyncSender<()>,
}

impl<T: Send + 'static> Latest<T> {
    pub fn new(name: &str, mut handle: impl FnMut(T) + Send + 'static) -> std::io::Result<Self> {
        let (wake, receiver) = mpsc::sync_channel(1);
        let slot = Arc::new(Mutex::new(None));
        let pending = Arc::clone(&slot);
        std::thread::Builder::new()
            .name(name.into())
            .spawn(move || {
                while receiver.recv().is_ok() {
                    let task = pending.lock().unwrap_or_else(|e| e.into_inner()).take();
                    if let Some(task) = task {
                        handle(task);
                    }
                }
            })?;
        Ok(Self { slot, wake })
    }

    pub fn submit(&self, task: T) {
        let replaced = self
            .slot
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .replace(task);
        drop(replaced);
        // Full means a notification is already pending for this same slot.
        let _ = self.wake.try_send(());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn burst_keeps_only_latest_waiting_value() {
        let (seen, rx) = mpsc::channel();
        let (resume, wait) = mpsc::channel();
        let worker = Latest::new("latest-test", move |value| {
            seen.send(value).unwrap();
            if value == 1 {
                wait.recv().unwrap();
            }
        })
        .unwrap();
        worker.submit(1);
        assert_eq!(rx.recv_timeout(Duration::from_secs(2)).unwrap(), 1);
        for value in 2..=100 {
            worker.submit(value);
        }
        resume.send(()).unwrap();
        assert_eq!(rx.recv_timeout(Duration::from_secs(2)).unwrap(), 100);
    }
}
