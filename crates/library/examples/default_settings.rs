//! Print the default settings as the library window receives them:
//! `cargo run -p library --example default_settings`.

fn main() {
    println!("{}", serde_json::to_string_pretty(&library::AppSettings::default()).unwrap());
}
