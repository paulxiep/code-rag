//! code-rag-engine: Platform-agnostic RAG pipeline algorithms
//!
//! Pure functions for intent classification, context building, retrieval scoring,
//! and query routing. No I/O, no HTTP, no filesystem — compiles to both native
//! and wasm32.

pub mod centrality;
pub mod cluster;
pub mod comparison;
pub mod config;
pub mod context;
pub mod file;
mod file_excerpt;
pub mod folder;
pub mod fusion;
pub mod graph;
mod grounding;
pub mod intent;
pub mod mermaid;
pub mod retriever;
pub mod text;
