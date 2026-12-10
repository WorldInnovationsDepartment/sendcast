# Footprint

Sendcast is built to run all day on a small machine (a Raspberry Pi) next to other services. This page records what it costs; `openspec/specs/resource-footprint/spec.md` sets the budget.

## Release binary

| Date | Version | Target | Size | Notes |
|---|---|---|---|---|
| 2026-12-05 | 0.1.0 | x86_64-apple-darwin | 7,540,944 bytes (7.2 MiB) | `cargo build --release`; opt-level `s`, LTO, one codegen unit, stripped. Fake connector and stub connectors included; LinkedIn, X and git-site not yet implemented |
| 2026-12-06 | 0.1.0 (62f3dab) | aarch64-apple-darwin | 9,492,272 bytes (9.1 MiB) | Same profile. 17 connectors: LinkedIn, X, git site, and groups 2 to 5 of add-connector-catalogue (Telegram, Discord, Slack, Bluesky, Farcaster, Mastodon, Lemmy, WordPress, DEV, Hashnode, Medium, Listmonk, Skool, Moltbook) |
| 2026-12-06 | 0.1.0 (7f190fc) | aarch64-apple-darwin | 10,927,632 bytes (10.4 MiB) | Same profile. All 34 connectors of add-connector-catalogue, Nostr included. Nostr alone added 316,720 bytes (+3.4%: `k256` with Schnorr only, `tokio-tungstenite` without its own TLS, reusing reqwest's rustls) |
| 2026-12-10 | 0.1.0 (add-post-analytics, on aca04eb) | aarch64-apple-darwin | 10,452,656 bytes (10.0 MiB) | Same profile. Post analytics added: `zip` (deflate only) and `quick-xml` for the LinkedIn export, plus the analytics code of X, YouTube and Instagram |

The binary holds everything the instance serves: templates, the stylesheet and both scripts are compiled in, and SQLite is bundled. Nothing else needs installing.

Dependencies are kept to what is used. The CLI has no argument-parsing library: its commands and flags are generated from the operation registry, which already knows every input's name, type and allowed values, so a parser would only describe the same inputs twice.

The ARM Linux size is recorded here once release builds exist (task 13.2).

## Memory

Measured by `scripts/measure-memory.sh`, which CI runs on every push to `main` and before each release. The script starts a stand-in platform and a release build, completes setup, stores 1,000 scheduled posts, connects four accounts of the stand-in platform with analytics on (each has 60 posts to discover and check), leaves the instance idle for 600 s, then uploads a 500 MB video and publishes it. Last, a separate process imports a LinkedIn export of nearly 10 MB, the largest an import accepts, whose posts carry random text so the file barely compresses. Resident memory is read from `/proc` (`VmHWM` for the peak); the job fails when a budget is exceeded.

| Date | Commit | Machine | Idle RSS, 1,000 posts, after 600 s | CPU time while idle | Peak RSS, 500 MB video uploaded and published | Peak RSS, 10 MB LinkedIn export imported |
|---|---|---|---|---|---|---|
| 2026-12-05 | e257b1f | GitHub Actions `ubuntu-latest` (x86_64, Ubuntu 26.04) | 12.3 MB | 0 s | 25.7 MB | — |
| 2026-12-06 | 62f3dab | MacBook (arm64, macOS 26.3), other builds running | 5.4 MB | 0 s | 27.0 MB (sampled with `ps`; no `/proc` on macOS) | — |
| 2026-12-06 | 7f190fc, all 34 connectors | MacBook (arm64, macOS 26.3) | 6.8 MB | 0 s | 25.3 MB (sampled with `ps`) | — |
| 2026-12-10 | add-post-analytics on aca04eb, analytics on for 4 accounts (240 posts tracked) | MacBook (arm64, macOS 26.3) | 9.3 MB | 0 s | 20.3 MB (sampled with `ps`) | 69.1 MB (9,624,770 bytes, 19,990 posts; sampled with `ps`) |
| Budget | | | 40 MB | negligible | 96 MB | 96 MB |

Source: https://github.com/WorldInnovationsDepartment/sendcast/actions/runs/47562586710 (job `memory`).

The 2026-12-06 row has every connector of groups 2 to 5 registered (task 5.3 of add-connector-catalogue): memory stays within budget, as connectors are plain code that runs only while publishing.

On the author's Raspberry Pi (aarch64, Debian 13) the installed service used 5.1 MB right after start with no posts, and 7.7 MB (7,900 KB RSS) after setup, two connected accounts and two published posts, 12 minutes after start (2026-12-05, 7d2f898).

The same Pi after the move to the user install (2026-12-06, install-without-sudo): the user service started at boot with nobody logged in, and used 9.4 MB (9,616 KB RSS) right after the reboot.

**`MemoryMax=256M` is not enforced on Raspberry Pi OS.** Its kernel boots with `cgroup_disable=memory`, so the memory controller is off and systemd cannot apply the limit, in the user install or the system install. Sendcast stays far below it anyway. To enforce it, add `cgroup_enable=memory` to `/boot/firmware/cmdline.txt` and reboot.

What keeps memory flat today, checked by tests:

1. Media is streamed in fixed-size chunks for hashing, storing and uploading; a 200 MiB file read through the chunk reader grows resident memory by less than 24 MiB (`tests/memory_chunk_reader.rs`).
2. The scheduler keeps no list of posts in memory: it sleeps until the earliest due time it reads from the database.
3. At most two publishes run at once.
4. Analytics collect one account at a time, beside publishing, and an idle instance sleeps until the next check is due.
5. An export is parsed as it is inflated, never held whole, and a sheet holds at most 20,000 rows. Before that limit a 10 MB file of 59,000 short posts peaked at 105.7 MB, over the budget.
