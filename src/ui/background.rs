use dispatch2::{DispatchQueue, MainThreadBound};
use objc2::MainThreadMarker;

pub fn run<T: Send + 'static>(
    mtm: MainThreadMarker,
    job: impl FnOnce() -> T + Send + 'static,
    done: impl FnOnce(T) + 'static,
) {
    let done = MainThreadBound::new(done, mtm);
    let work = move || {
        let result = job();
        DispatchQueue::main().exec_async(move || {
            let mtm = MainThreadMarker::new().expect("the main queue runs on the main thread");
            done.into_inner(mtm)(result);
        });
    };
    let _ = std::thread::Builder::new().name("search".to_owned()).spawn(work);
}
