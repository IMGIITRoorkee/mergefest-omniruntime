//! End-to-end tests: a bundle goes in, a run comes out.
//!
//! These run with the runtime crate's tests (`cargo test -p omnirt-runtime`). The test
//! apps are small `.wat` files in `tests/fixtures`, so no Rust-to-wasm toolchain is needed.

mod support;

mod clock;
mod components;
mod context;
mod fuel;
mod isolation;
mod lifecycle;
mod limits;
mod loading;
mod network;
