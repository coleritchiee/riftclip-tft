//! The online match history: signing in to the user's own Supabase project
//! with an emailed code, and uploading the library's matches to it.
//!
//! Only match information is uploaded (no recordings, clips or file paths).
//! Row level security on the project keeps the rows readable by the signed-in
//! user alone.

mod api;
mod clips;
mod sync;

pub use api::{Client, Config, Error, Session};
pub use clips::{sync_clips, ClipOptions, ClipReport};
pub use sync::{payload, sync, Report};

use library::Library;

/// Where the sign-in is kept, next to the settings.
const SESSION_KEY: &str = "cloud_session";

pub fn load_session(lib: &Library) -> Option<Session> {
    lib.value(SESSION_KEY).ok().flatten().and_then(|j| serde_json::from_str(&j).ok())
}

pub fn save_session(lib: &Library, session: &Session) -> Result<(), Error> {
    let json = serde_json::to_string(session).map_err(|e| Error::Other(e.to_string()))?;
    lib.set_value(SESSION_KEY, Some(&json)).map_err(|e| Error::Other(e.to_string()))
}

/// Sign out: forget the sign-in and what was uploaded, so signing in again
/// (perhaps to another project) uploads the whole library.
pub fn sign_out(lib: &Library) -> Result<(), Error> {
    lib.set_value(SESSION_KEY, None).map_err(|e| Error::Other(e.to_string()))?;
    lib.clear_cloud_synced().map_err(|e| Error::Other(e.to_string()))
}
