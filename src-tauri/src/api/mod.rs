//! The commands the UI invokes. Each one hands its work to its area's module;
//! argument names are the camelCase keys the UI sends, in snake_case.

pub mod archive;
pub mod desktop;
pub mod drives;
pub mod files;
pub mod jobs;
pub mod launch;
pub mod library;
pub mod network;
pub mod preview;
pub mod remote;
pub mod search;
