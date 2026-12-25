//! A shared loopback authority for isolated two-controller tests.
#[path = "../../../tests/support/local_pair.rs"]
mod local;
use exa_native_client::settings::Startup;
use std::path::Path;
pub(crate) fn session<T>(
    dir: &Path,
    names: [&str; 2],
    restart: bool,
    run: impl FnOnce(&[Startup; 2]) -> T,
) -> T {
    let cert = dir.join(if restart { "second.der" } else { "first.der" });
    let server = local::Authority::start(dir, &cert).unwrap();
    let address = server.address;
    let starts = names.map(|name| {
        Startup::resolve(
            [
                "--connect",
                "--server",
                &address.to_string(),
                "--cert",
                cert.to_str().unwrap(),
                "--name",
                name,
            ],
            dir,
            Some(dir),
            |_| None,
        )
        .unwrap()
    });
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| run(&starts)));
    server.stop().unwrap();
    let files = names.map(|name| format!("{name}.uuid"));
    local::released(dir, [&files[0], &files[1]]).unwrap();
    eprintln!("Shutdown restart={restart}: verified three locks and loopback port");
    result.unwrap_or_else(|error| std::panic::resume_unwind(error))
}
