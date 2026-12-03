mod chat_view;
mod intent_badge;
mod sources_panel;

#[cfg(feature = "legacy-gemini")]
mod auth_panel;

#[cfg(feature = "standalone")]
mod topology_view;

#[cfg(feature = "legacy-gemini")]
pub use auth_panel::AuthPanel;
pub use chat_view::ChatView;
pub use intent_badge::IntentBadge;
pub use sources_panel::SourcesPanel;

#[cfg(feature = "standalone")]
pub use topology_view::TopologyView;
