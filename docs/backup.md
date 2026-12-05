# Backup and moving an instance

An instance is its data directory (`SENDCAST_DATA_DIR`):

| File | What it holds | Needed to restore |
|---|---|---|
| `sendcast.db` | Posts, targets, accounts, groups, settings, sealed credentials | Yes |
| `sendcast.db-wal`, `sendcast.db-shm` | SQLite's write-ahead log while running | No, when you use `sendcast backup` |
| `secret.key` | The key that unseals stored credentials (absent if `SENDCAST_SECRET_KEY` is used) | Yes |
| `media/` | Uploaded images and video, named by their SHA-256 | Yes, for posts not yet published |

## Back up while running

```
sendcast backup /path/to/sendcast-2027-01-10.db
```

This writes one consistent copy of the database while the instance keeps serving. It never overwrites an existing file. Copy `secret.key` and `media/` next to it.

Keep the key apart from database backups that leave the machine: anyone with both can read every token. Supplying the key through `SENDCAST_SECRET_KEY` instead of the file keeps it out of the data directory altogether.

## Move to another machine

1. Stop the instance.
2. Copy the backup as `sendcast.db`, plus `secret.key` (or set the same `SENDCAST_SECRET_KEY`) and `media/`, into the new data directory.
3. Start Sendcast there. Accounts, groups and posts are present, and the accounts work because the key matches.
4. If the public address changed, add the new redirect addresses to your LinkedIn and X developer apps.
