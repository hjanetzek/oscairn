// SPDX-License-Identifier: AGPL-3.0-or-later
//! The control layer in Rust (RFC 0049 step 4), grown beside the C++ one in core/control/src and
//! checked against it on the control transcripts (core/control/tests/replay.py).

pub mod files;
pub mod json;
pub mod local_socket;
pub mod local_transport;
pub mod rpc;
pub mod session;
mod sys;
pub mod transcript;
pub mod transport;

pub use local_socket::{LocalClient, LocalServer};
pub use rpc::JsonRpc;
pub use session::Session;
