use std::sync::{Mutex, MutexGuard, PoisonError};

use tauri::async_runtime::JoinHandle;

const BUSY: &str = "A match or a tournament is already running.";

/// The one match or tournament the app runs at a time.
#[derive(Default)]
pub struct Activity(Mutex<Option<Task>>);

struct Task {
    stop: Box<dyn Fn() + Send>,
    done: JoinHandle<()>,
}

impl Activity {
    fn lock(&self) -> MutexGuard<'_, Option<Task>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Fails if something is running, to find out before starting any player.
    pub fn check_idle(&self) -> Result<(), String> {
        idle(&self.lock())
    }

    /// Runs `task`, which must save and end soon after `stop` is called.
    pub fn run(
        &self,
        stop: impl Fn() + Send + 'static,
        task: impl Future<Output = ()> + Send + 'static,
    ) -> Result<(), String> {
        let mut running = self.lock();
        idle(&running)?;
        *running = Some(Task {
            stop: Box::new(stop),
            done: tauri::async_runtime::spawn(task),
        });
        Ok(())
    }

    /// Asks what is running to stop.
    pub fn stop(&self) {
        if let Some(task) = self.lock().as_ref() {
            (task.stop)();
        }
    }

    /// Asks what is running to stop and returns the task that ends once it is saved.
    pub fn close(&self) -> Option<JoinHandle<()>> {
        let task = self.lock().take()?;
        (task.stop)();
        Some(task.done)
    }
}

fn idle(running: &Option<Task>) -> Result<(), String> {
    match running {
        Some(task) if !task.done.inner().is_finished() => Err(BUSY.to_owned()),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use tokio::sync::Notify;

    use super::*;

    #[tokio::test]
    async fn runs_one_task_at_a_time_until_it_stops() {
        let activity = Activity::default();
        let stopped = Arc::new(Notify::new());
        let (stop, wait) = (stopped.clone(), stopped);
        activity
            .run(
                move || stop.notify_one(),
                async move { wait.notified().await },
            )
            .unwrap();
        assert_eq!(activity.check_idle(), Err(BUSY.to_owned()));
        assert_eq!(activity.run(|| {}, async {}), Err(BUSY.to_owned()));
        activity.close().unwrap().await.unwrap();
        assert_eq!(activity.check_idle(), Ok(()));
        assert!(activity.close().is_none());
        activity.run(|| {}, async {}).unwrap();
    }
}
