//! Pair two independently isolated virtual-input windows with one authoritative server.
use super::*;
use std::{path::PathBuf, thread};
use storage::fixture::{create, directory, pin, read};

#[cfg(test)]
#[path = "drops/pixels.rs"]
mod pixels;
#[path = "drops/review.rs"]
mod review;
#[path = "drops/server.rs"]
mod server;
pub(super) use server::Host;

const PROFILE: &str = "exa-native-drops-v2";
const ROLES: [&str; 2] = ["alice", "bob"];

fn audit(run: &Path, report: &Value) -> Result<Value> {
    review::participants(report)?;
    review::pair(run, report)
}
fn paths(args: &[String], target: &Path) -> Result<(PathBuf, PathBuf)> {
    let [id, number] = args else {
        bail!("Expected window ID and fixture number")
    };
    storage::validate_id(id)?;
    let n = number.parse::<i64>()?;
    ensure!(n > 0 && number == &n.to_string());
    Ok((
        target.join(format!("r10-native-{id}")),
        target.join(format!("m9t-world-{n}")),
    ))
}

fn image(exe: &Path, receipt: &Path, repo: &Path, client: bool) -> Result<(File, Value)> {
    local(exe)?;
    let build = records::parse(std::str::from_utf8(&read(receipt, 1 << 20)?)?)?;
    let mut file = File::options().read(true).share_mode(1).open(exe)?;
    ensure!(file.metadata()?.len() <= 512 << 20);
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes)?;
    if client {
        check_build(Mode::Demo, &build, repo, exe, &bytes)?;
        ensure!(bytes
            .windows(PROFILE.len())
            .any(|v| v == PROFILE.as_bytes()));
    } else {
        let a = &build["artifact"];
        records::fields(
            a,
            &json!({"reason":"compiler-artifact","manifest_path":path(&repo.join("crates/server").join("Cargo.toml"))?,"executable":path(exe)?}),
        )?;
        records::fields(&a["target"], &json!({"kind":["bin"],"name":"exa-server"}))?;
        ensure!(
            a["profile"]["test"] == false
                && bytes.starts_with(b"MZ")
                && build["sha256"] == sha256(&bytes)
        );
    }
    Ok((file, build))
}

fn participant(exe: &Path, root: &Path, world: &Path, role: &str, desk: &str) -> Result<Value> {
    let dir = root.join(role);
    let identity = world.join(format!("{role}.uuid"));
    let block = child_environment(Mode::Demo, &dir, desk, Some(&identity))?;
    let app = path(exe)?;
    let cmd = command(&[app])?;
    let mut r = json!({"host":"wgpu","mode":"native-drops","profile":PROFILE,
        "command":[app],"desktop":desk,"adapter":ADAPTER,"role":role,"run":path(&dir)?,
        "timeout_seconds":native::LIMIT,"timeout":false,"passed":false});
    let result = run_client(app, &cmd, desk, &block, &dir, &mut r, "drops");
    save(&dir.join("window.json"), &mut r, &result)?;
    result.with_context(|| format!("{role} window failed"))?;
    Ok(r)
}

fn launch(run: &Path, world: &Path, client: &Path, server: &Path, r: &mut Value) -> Result<()> {
    let host = server::Host::start(server, run, world)?;
    r["server_pid"] = json!(host.pid());
    let cert = read(&run.join("server.der"), 16384)?;
    ensure!(!cert.is_empty());
    r["certificate"] = json!(sha256(&cert));
    let mut pinned = Vec::new();
    for role in ROLES {
        let dir = run.join(role);
        let user = dir.join("user");
        for p in [&dir, &user] {
            fs::create_dir(p)?;
            pinned.push(directory(p)?);
        }
        create(&user.join("cert.der"), &cert)?;
    }
    let a = native::random_name()?;
    let b = native::random_name()?;
    ensure!(a != b);
    let (first, second) = thread::scope(|scope| {
        let alice = scope.spawn(|| participant(client, run, world, "alice", &a));
        let bob = participant(client, run, world, "bob", &b);
        (alice.join(), bob)
    });
    let stopped = host.stop();
    r["alice"] = first.map_err(|_| anyhow::anyhow!("Window thread panicked"))??;
    r["bob"] = second?;
    stopped?;
    r["after"] = server::stopped(world, run, &r["before"])?;
    r["audit"] = audit(run, r)?;
    Ok(())
}

pub(in super::super) fn run(args: &[String]) -> Result<()> {
    ensure!(env::var("EXA_R10_ADAPTER")? == ADAPTER);
    let repo = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap();
    let target = repo.join("target");
    let (run, world) = paths(args, &target)?;
    let _pins = pin(&world)?;
    let _logs = directory(&run.with_extension("logs"))?;
    let _debug = directory(&target.join("debug"))?;
    let client = target.join("debug").join("exa.exe");
    let server = target.join("debug").join("exa-server.exe");
    let (_client, client_build) = image(&client, &run.with_extension("build.json"), repo, true)?;
    let (_server, server_build) = image(&server, &run.with_extension("server.json"), repo, false)?;
    let before = server::snapshot(&world, false)?;
    fs::create_dir(&run)?;
    let _run = directory(&run)?;
    create(&run.join("source"), args[1].as_bytes())?;
    create(
        &world.join("windows"),
        run.file_name().unwrap().as_encoded_bytes(),
    )?;
    let mut r = json!({"profile":PROFILE,"passed":false,"run":args[0],"source":args[1],"client":client_build,
        "server":server_build,"before":before});
    let status = launch(&run, &world, &client, &server, &mut r);
    save(&run.join("native-drops.json"), &mut r, &status)?;
    status
}

#[test]
fn paths_require_two_distinct_canonical_identifiers() {
    let id = "6606451959dc4235921dcff767ab5b87";
    let target = Path::new("target");
    let test = |a: &str, b: &str| paths(&[a.to_owned(), b.to_owned()], target);
    assert_eq!(
        test(id, "10").unwrap(),
        (
            target.join(format!("r10-native-{id}")),
            target.join("m9t-world-10")
        )
    );
    for bad in ["0", "-2", "00", "001", "../1", "1.0", "1 "] {
        assert!(test(id, bad).is_err());
    }
    assert!(test(&id.to_uppercase(), "1").is_err());
    assert!(test(&id.replace('4', "5"), "1").is_err());
}
