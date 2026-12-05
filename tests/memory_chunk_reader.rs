//! Reading a 200 MB file through the chunk reader keeps resident memory flat.
//! Alone in its own test binary so other tests do not move the measurement.

use std::io::Write;

fn rss_kib() -> u64 {
    let pid = std::process::id().to_string();
    let out = std::process::Command::new("ps").args(["-o", "rss=", "-p", &pid]).output().expect("ps");
    String::from_utf8_lossy(&out.stdout).trim().parse().expect("rss")
}

#[tokio::test]
async fn reading_a_200_mb_file_keeps_memory_flat() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("big.bin");
    {
        let mut f = std::io::BufWriter::new(std::fs::File::create(&path).unwrap());
        let block = vec![7u8; 1024 * 1024];
        for _ in 0..200 {
            f.write_all(&block).unwrap();
        }
    }
    let mut reader = sendcast::media::ChunkReader::open(&path, 4 * 1024 * 1024).await.unwrap();
    // Baseline once the reader's buffers exist, so only growth while streaming is measured.
    let mut total = reader.next_chunk().await.unwrap().unwrap().len() as u64;
    let before = rss_kib();
    let mut peak = before;
    while let Some(chunk) = reader.next_chunk().await.unwrap() {
        total += chunk.len() as u64;
        if total.is_multiple_of(32 * 1024 * 1024) {
            peak = peak.max(rss_kib());
        }
    }
    peak = peak.max(rss_kib());
    assert_eq!(total, 200 * 1024 * 1024);
    let growth_mib = (peak.saturating_sub(before)) / 1024;
    assert!(growth_mib < 24, "memory grew by {growth_mib} MiB while reading 200 MiB");
}
