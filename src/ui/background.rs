use dispatch2::{DispatchQueue, MainThreadBound};
use objc2::MainThreadMarker;

pub fn run<T: Send + 'static>(
    mtm: MainThreadMarker,
    job: impl FnOnce() -> T + Send + 'static,
    done: impl FnOnce(T) + 'static,
) {
    let work = reporting(mtm, job, done);
    let _ = std::thread::Builder::new().name("search".to_owned()).spawn(work);
}

pub fn run_in_turn<T: Send + 'static>(
    queue: &DispatchQueue,
    mtm: MainThreadMarker,
    job: impl FnOnce() -> T + Send + 'static,
    done: impl FnOnce(T) + 'static,
) {
    queue.exec_async(reporting(mtm, job, done));
}

fn reporting<T: Send + 'static>(
    mtm: MainThreadMarker,
    job: impl FnOnce() -> T + Send + 'static,
    done: impl FnOnce(T) + 'static,
) -> impl FnOnce() + Send + 'static {
    let done = MainThreadBound::new(done, mtm);
    move || {
        let result = job();
        DispatchQueue::main().exec_async(move || {
            let mtm = MainThreadMarker::new().expect("the main queue runs on the main thread");
            done.into_inner(mtm)(result);
        });
    }
}
