//! Live integration tests against the real U:Stream server. Run explicitly:
//! cargo test --test live -- --ignored --nocapture

#![forbid(unsafe_code)]

use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use ustream_dl::{Client, Kind, Quality, build_rows, parse_target, plan_jobs};

const URL: &str = "https://ustream.univie.ac.at/paella8/ui/watch.html?id=388c9021-3cc6-4a5a-b317-26ea15205dc5";
const MP3_URL: &str = "https://media.ustream.univie.ac.at/u_stream/engage-player/388c9021-3cc6-4a5a-b317-26ea15205dc5/786427ed-8f55-4551-8102-4537e0ad22dc/6116581c-6233-4bc6-b7bb-65e7e366fb76.mp3";

#[test]
#[ignore]
fn live_resolve_and_download_audio() {
    let client = Client::new();
    let target = parse_target(URL, None).expect("parse");
    assert_eq!(target.kind, Some(Kind::Event));
    let (events, _title) =
        ustream_dl::resolve(&client, &target, false, &|m| println!("log: {m}")).expect("resolve");
    assert!(!events.is_empty());
    let rows = build_rows(&events, Quality::None, true, true, "en");
    let dir = PathBuf::from(std::env::temp_dir().join("ustream-dl-live-test"));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let jobs = plan_jobs(&rows, &dir);
    println!("{} jobs in {:?}", jobs.len(), dir);
    assert!(!jobs.is_empty(), "no jobs planned");
    let stop = AtomicBool::new(false);
    let http = client.http();
    for (url, path, size, label) in jobs {
        let (status, p) = ustream_dl::download(http, &url, &path, size, &stop, None, &label, 3);
        println!("{status} {}", p.display());
        assert_eq!(status, "ok");
        let meta = std::fs::metadata(&p).unwrap();
        if let Some(exp) = size {
            assert_eq!(meta.len(), exp, "size mismatch for {}", p.display());
        }
        // finished file must be skipped on a re-run
        let (status2, _) = ustream_dl::download(http, &url, &p, size, &stop, None, &label, 3);
        assert_eq!(status2, "skip");
    }
}

#[test]
#[ignore]
fn live_resume_from_partial_part_file() {
    let client = Client::new();
    let dir = std::env::temp_dir().join("ustream-resume-test");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let final_path = dir.join("2024-04-04_Session 18 DSC 1728.mp3");
    let part = dir.join("2024-04-04_Session 18 DSC 1728.mp3.part");
    // pre-download the first 64 KiB as a stale .part, as a previous interrupted run would leave it
    let head = client
        .http()
        .get(MP3_URL)
        .header("Range", "bytes=0-65535")
        .send()
        .unwrap();
    std::fs::write(&part, head.bytes().unwrap()).unwrap();
    println!("pre-existing .part: {} bytes", std::fs::metadata(&part).unwrap().len());
    let stop = AtomicBool::new(false);
    let (status, p) = ustream_dl::download(
        client.http(), MP3_URL, &final_path, Some(168992), &stop, None, "resume-test", 3,
    );
    println!("status={status} final={} bytes", std::fs::metadata(&p).unwrap().len());
    assert_eq!(status, "ok");
    assert_eq!(std::fs::metadata(&p).unwrap().len(), 168992);
    assert!(!part.exists(), ".part should be renamed away");
}
