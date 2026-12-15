// Compiled as an ordinary external consumer, and used unchanged by the
// in-crate lab with a genuine host-issued Endpoint and Packet.
use lensweft_runtime::studio_evidence::{Endpoint, Frame, Packet};

pub fn offer(endpoint: &mut Endpoint, packet: Packet) -> bool {
    endpoint.deliver(packet)
}

pub fn render(endpoint: &Endpoint) -> Frame {
    endpoint.frame()
}

pub fn close(endpoint: &mut Endpoint) {
    endpoint.detach();
}
