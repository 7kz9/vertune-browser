// The profile module has no platform or WebView dependencies.
pub mod network;
pub mod profile;
pub mod sharing;
pub mod transfer;

#[cfg(test)]
mod transfer_tests;

pub mod art;

pub mod cosmetic;

// Credential parsing and Xray configuration also run in host-side tests.
pub mod vless_core;
pub mod vless_subscription;

pub mod subscription_device;
