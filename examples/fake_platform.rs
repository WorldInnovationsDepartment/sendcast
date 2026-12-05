//! Runs the fake connector's stand-in platform on its own and prints its address, for the memory
//! measurement (`scripts/measure-memory.sh`) and demos. Point an instance at it with
//! `SENDCAST_FAKE_CONNECTOR=<address>`. Request bodies are counted, never kept in full.

#[tokio::main]
async fn main() {
    let platform = sendcast::testing::fake_platform().await;
    println!("{}", platform.base);
    loop {
        tokio::time::sleep(std::time::Duration::from_secs(3600)).await;
        platform.clear_log();
    }
}
