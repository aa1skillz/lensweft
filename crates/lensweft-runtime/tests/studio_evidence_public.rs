//! Ordinary downstream linker and API check. The quarantined Runtime installs
//! no external host registration, so this crate cannot mint a live endpoint.
#[path = "support/passive_studio_consumer.rs"]
mod downstream;

use lensweft_runtime::studio_evidence::{Endpoint, Frame, Packet};

#[test]
fn links_passive_consumer_without_importing_runtime_authority() {
    let offer: fn(&mut Endpoint, Packet) -> bool = downstream::offer;
    let render: fn(&Endpoint) -> Frame = downstream::render;
    let close: fn(&mut Endpoint) = downstream::close;
    std::hint::black_box((offer, render, close));
}
