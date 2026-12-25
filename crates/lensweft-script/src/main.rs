//! Only the worker, for the tests of this crate. The app is its own worker.
fn main() {
    lensweft_script::worker_if_asked();
}
