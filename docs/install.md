# Install

Sendcast is one binary. It keeps everything (database, secret key, media) in one data directory and listens on `127.0.0.1:8484`, so by default nothing outside the machine can reach it. Read `docs/security.md` before you make it reachable from other devices.

## Linux with systemd (a Raspberry Pi or a small server)

```sh
curl -fsSL https://raw.githubusercontent.com/WorldInnovationsDepartment/sendcast/main/install.sh | sh -s -- --service
```

The script:

1. Downloads the release binary for the machine (x86-64 or 64-bit ARM Linux, or Apple-silicon macOS) and checks its SHA-256.
2. Puts it in `/usr/local/bin/sendcast`.
3. With `--service`, installs `packaging/sendcast.service` as `/etc/systemd/system/sendcast.service`, writes `/etc/sendcast.env` with the machine's time zone, and starts the service.

The service runs as a dynamic user without a login. Its data directory is `/var/lib/sendcast` (mode 700), and settings come from `/etc/sendcast.env` (see `docs/configuration.md`). Read the log with:

```sh
journalctl -u sendcast -f
```

On its first start Sendcast logs a one-time link to set your password:

```sh
sudo journalctl -u sendcast | grep -A1 'First start'
```

## Reach it from your phone and laptop: Tailscale Serve

Tailscale Serve gives the instance an `https` address that only your own devices on the tailnet can open. Sendcast itself keeps listening on `127.0.0.1`.

1. Install Tailscale on the machine and sign in: https://tailscale.com/download
2. In the Tailscale admin console enable **MagicDNS** and **HTTPS certificates** (DNS page). The first `tailscale serve` prints a link to enable Serve for the tailnet if it is off.
3. Publish the port:

   ```sh
   sudo tailscale serve --bg 8484
   tailscale serve status
   ```

4. Put the address `tailscale serve status` shows in `/etc/sendcast.env` and restart. Platform logins and the secure cookie depend on it.

   ```sh
   echo 'SENDCAST_PUBLIC_URL=https://<machine>.<tailnet>.ts.net' | sudo tee -a /etc/sendcast.env
   sudo systemctl restart sendcast
   sudo journalctl -u sendcast -n 5    # a fresh setup link with the https address
   ```

5. Open the setup link on any device on the tailnet and choose your password.

## Container

```sh
docker run -d --name sendcast -p 127.0.0.1:8484:8484 -v sendcast-data:/data \
  -e SENDCAST_TIME_ZONE=Europe/Kyiv ghcr.io/worldinnovationsdepartment/sendcast:latest
docker logs sendcast 2>&1 | grep -A1 'First start'
```

The image holds only the static binary and CA certificates, for `linux/amd64` and `linux/arm64`. Keep the `127.0.0.1:` in `-p` so the port is not open to the network.

## From source

```sh
cargo build --release
./target/release/sendcast serve
```

Rust 1.88 or newer is needed. A static Linux binary for the machine you are on: `docker build -t sendcast . && docker cp $(docker create sendcast):/sendcast ./sendcast`.

## Upgrade

Run the install script again (without `--service` if the unit is already there), then `sudo systemctl restart sendcast`. Database migrations run on start. Back up first, see `docs/backup.md`.

## Uninstall

```sh
sudo systemctl disable --now sendcast
sudo rm /etc/systemd/system/sendcast.service /usr/local/bin/sendcast /etc/sendcast.env
sudo rm -rf /var/lib/private/sendcast   # deletes every post, account and media file
sudo tailscale serve reset              # removes the tailnet address; check status first if Serve publishes anything else
```
