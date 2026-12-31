# Install

Sendcast is one binary. It keeps everything (database, secret key, media) in one data directory and listens on `127.0.0.1:8484`, so by default nothing outside the machine can reach it. Read `docs/security.md` before you make it reachable from other devices.

## Linux with systemd (a Raspberry Pi, a VM or a small server)

```sh
curl -fsSL https://raw.githubusercontent.com/WorldInnovationsDepartment/sendcast/main/install.sh | sh
```

No sudo. The script prints its plan first, then:

1. Downloads the release binary for the machine (x86-64 or 64-bit ARM Linux, or Apple-silicon macOS) and checks its SHA-256.
2. Puts it in `~/.local/bin/sendcast` (or `SENDCAST_BIN_DIR`), and says how to add the folder to `PATH` if it is not there.
3. Writes a user service, `~/.config/systemd/user/sendcast.service`, and the settings file `~/.config/sendcast/env` with the machine's time zone (see `docs/configuration.md`).
4. If the machine allows it, adds `~/.config/systemd/user/sendcast.service.d/isolation.conf`, which hides the rest of your home folder and the system from the service. It tells you whether you got this full isolation or the basic sandbox.
5. Starts the service and turns on lingering (`loginctl enable-linger`), so Sendcast starts at boot and keeps running after you log out. If your system does not allow that without a password, the script says so and prints the `sudo loginctl enable-linger` command. Without it, Sendcast stops when you log out.
6. Prints the one-time link to choose your password.

Data lives in `~/.local/share/sendcast` (mode 700). The commands you run in a shell use the same data and settings as the service.

```sh
sendcast setup-link                     # a fresh one-time setup link, until setup is done
systemctl --user status sendcast
journalctl --user -u sendcast -f        # its log; may be empty where the journal is kept in memory only
```

Options: `--dry-run` prints the plan and changes nothing, `--version v0.1.0` installs that release, `--no-service` installs only the program. `--help` lists them all.

### Read it before you run it

The installer is one file. Everything it writes is in it, and it downloads nothing else but the release binary and its checksum. The body is wrapped in a function that runs on the last line, so a download cut off halfway runs nothing. To read it first, take it from a release tag rather than `main`:

```sh
curl -fsSLO https://raw.githubusercontent.com/WorldInnovationsDepartment/sendcast/v0.8.0/install.sh
less install.sh          # or ask your AI assistant to review it
sh install.sh --dry-run  # what it would do
sh install.sh
```

The checksum guards against a broken download. It does not prove who built the binary, because it comes from the same place.

### The system install (`--system`), and why it needs sudo

```sh
curl -fsSL https://raw.githubusercontent.com/WorldInnovationsDepartment/sendcast/main/install.sh | sh -s -- --system
```

The system install runs Sendcast as its own user, made up by systemd for the service (`DynamicUser`), inside a sandbox:

1. Your other programs cannot read its secret key, database and platform tokens. In the user install, anything running as you can.
2. It cannot see your home folder or write anywhere but its data directory.

Creating that service in `/etc/systemd/system` is what needs sudo. The script shows which steps use sudo and asks before it starts; `--yes` answers for scripts. It puts the binary in `/usr/local/bin/sendcast`, the unit in `/etc/systemd/system/sendcast.service`, settings in `/etc/sendcast.env` (both owned by root; the settings are readable by root only), and data in `/var/lib/sendcast` (mode 700). Read the log, and the first-start setup link, with:

```sh
sudo journalctl -u sendcast | grep -A1 'First start'
```

Running the script as root also gives the system install.

## Reach it from your phone and laptop: Tailscale Serve

Tailscale Serve gives the instance an `https` address that only your own devices on the tailnet can open. Sendcast itself keeps listening on `127.0.0.1`.

1. Install Tailscale on the machine and sign in: https://tailscale.com/download
2. In the Tailscale admin console enable **MagicDNS** and **HTTPS certificates** (DNS page). The first `tailscale serve` prints a link to enable Serve for the tailnet if it is off.
3. Publish the port:

   ```sh
   sudo tailscale serve --bg 8484
   tailscale serve status
   ```

4. Put the address `tailscale serve status` shows in the settings file and restart. Platform logins and the secure cookie depend on it.

   User install:

   ```sh
   echo 'SENDCAST_PUBLIC_URL=https://<machine>.<tailnet>.ts.net' >> ~/.config/sendcast/env
   systemctl --user restart sendcast
   sendcast setup-link                 # a fresh setup link with the https address
   ```

   System install:

   ```sh
   echo 'SENDCAST_PUBLIC_URL=https://<machine>.<tailnet>.ts.net' | sudo tee -a /etc/sendcast.env
   sudo systemctl restart sendcast
   sudo journalctl -u sendcast -n 5    # a fresh setup link with the https address
   ```

5. Open the setup link on any device on the tailnet and choose your password. Then scan the QR code with an authenticator app (Google Authenticator, 1Password, Authy and others) and type its 6-digit code: two-step sign-in is on by default, and every later sign-in asks for a code. Lost the phone? `sendcast reset-two-factor` on the machine removes it, and the next sign-in shows a new QR code.
6. On your laptop, point the CLI and MCP clients at the same address: `SENDCAST_URL=https://<machine>.<tailnet>.ts.net`, with an API token in `~/.config/sendcast/token`. See [the CLI](cli.md#local-and-remote-mode) and [the MCP server](mcp.md).

## A public address for platform reviews: Cloudflare Tunnel

TikTok, and other platforms with an app review, need more than a private address: a public website with a privacy policy and terms of service, all on a domain you verified, and an `https` address their servers can download photos from. Sendcast serves the pages itself, open to everyone:

| Page | What it is |
|---|---|
| `/about` | The front page: what Sendcast is, what it does with connected accounts, and links to sign in, the privacy policy and the terms. `/` shows the same page to anyone not signed in |
| `/privacy` | The privacy policy |
| `/terms` | The terms of service |

Name yourself and a contact address on them, in the settings file:

```sh
cat >> ~/.config/sendcast/env <<'ENV'
SENDCAST_OPERATOR=Your Name
SENDCAST_CONTACT=you@example.com
ENV
```

A Cloudflare Tunnel puts the instance on a subdomain of a domain whose DNS is on Cloudflare, with no open port on your router. The machine connects out to Cloudflare; Sendcast keeps listening on `127.0.0.1`.

1. In the Cloudflare dashboard open **Zero Trust → Networks → Tunnels → Create a tunnel**, choose **Cloudflared**, and name it (for example `sendcast-pi`).
2. Install the connector with the command the dashboard shows. On a 64-bit Raspberry Pi OS:

   ```sh
   curl -fsSLo cloudflared.deb https://github.com/cloudflare/cloudflared/releases/latest/download/cloudflared-linux-arm64.deb
   sudo dpkg -i cloudflared.deb
   sudo cloudflared service install <token from the dashboard>
   ```

3. Add a **public hostname**: subdomain `sendcast`, your domain, service type `HTTP`, URL `127.0.0.1:8484`. Cloudflare creates the DNS record itself: a proxied `CNAME` from `sendcast` to `<tunnel id>.cfargotunnel.com`. Do not add an `A` record for it.
4. Set the public address and restart:

   ```sh
   echo 'SENDCAST_PUBLIC_URL=https://sendcast.example.com' >> ~/.config/sendcast/env
   systemctl --user restart sendcast
   curl -fsS https://sendcast.example.com/privacy | head -5
   ```

5. Guard everything but the public pages with **Cloudflare Access** (Zero Trust → Access → Applications), so strangers never reach the sign-in page at all (see [the security limits](security.md)):
   1. A self-hosted application for `sendcast.example.com` (no path) with an **Allow** policy for your own email address. Sendcast's own two-step sign-in still applies behind it.
   2. A second self-hosted application with a **Bypass** policy for **Everyone**, whose destinations are the paths `about`, `privacy`, `terms`, `static/*`, `favicon.ico` and `public/media/*`. The most specific path wins, so these stay public.
   3. If agents use upload links (`sendcast mcp`, see [the MCP server](mcp.md)), add `api/v1/media/upload/link/*` to the bypass: each link carries its own single-use token. Point the CLI and MCP clients at your Tailscale address, or create an Access service token for them.

   With Access, `/` asks for your Cloudflare sign-in, so give platforms `/about` as the website address.

6. Keep **Bot Fight Mode** off for the domain (Security → Bots), or skip it for `/public/media/`: platforms download photos from there with automated requests, and a challenge page makes those downloads fail.

`sudo cloudflared service uninstall` removes the connector; delete the tunnel and its DNS record in the dashboard.

## Container

```sh
docker run -d --name sendcast -p 127.0.0.1:8484:8484 -v sendcast-data:/data \
  -e SENDCAST_TIME_ZONE=Europe/Kyiv ghcr.io/worldinnovationsdepartment/sendcast:latest
docker logs sendcast 2>&1 | grep -A1 'First start'
```

The image holds only the static binary and CA certificates, for `linux/amd64` and `linux/arm64`. Keep the `127.0.0.1:` in `-p` so the port is not open to the network.

To reach it from your other devices, publish the port with [Tailscale Serve](#reach-it-from-your-phone-and-laptop-tailscale-serve) as above (`sudo tailscale serve --bg 8484` on the host) and give the container its address. Platform logins and the secure cookie depend on it:

```sh
docker run -d --name sendcast -p 127.0.0.1:8484:8484 -v sendcast-data:/data \
  -e SENDCAST_TIME_ZONE=Europe/Kyiv \
  -e SENDCAST_PUBLIC_URL=https://<machine>.<tailnet>.ts.net \
  ghcr.io/worldinnovationsdepartment/sendcast:latest
```

## From source

```sh
cargo build --release
./target/release/sendcast serve
```

Rust 1.89 or newer is needed. A static Linux binary for the machine you are on: `docker build -t sendcast . && docker cp $(docker create sendcast):/sendcast ./sendcast`.

## Upgrade

Run the install script again. It finds the install you have and upgrades it in place: a user install is restarted for you; a system install keeps its unit and the script restarts it (with sudo; add `--service` to also rewrite the unit). Database migrations run on start. Back up first, see `docs/backup.md`.

The script never switches modes by itself. With a system install present it refuses `--user`, because a user install next to it would be a second, empty instance on the same port.

## Move from a system install to a user install

Back up first (`docs/backup.md`). Then, as the user who will own Sendcast:

```sh
sudo systemctl disable --now sendcast
mkdir -p ~/.local/share ~/.config/sendcast
sudo cp -a /var/lib/private/sendcast ~/.local/share/sendcast       # includes secret.key
sudo chown -R "$(id -un):$(id -gn)" ~/.local/share/sendcast
chmod 700 ~/.local/share/sendcast
sudo cat /etc/sendcast.env > ~/.config/sendcast/env && chmod 600 ~/.config/sendcast/env
sudo rm /etc/systemd/system/sendcast.service /etc/sendcast.env /usr/local/bin/sendcast
sudo systemctl daemon-reload
curl -fsSL https://raw.githubusercontent.com/WorldInnovationsDepartment/sendcast/main/install.sh | sh
```

Check that your posts and accounts are there, then remove the old data: `sudo rm -rf /var/lib/private/sendcast`.

## Uninstall

User install:

```sh
systemctl --user disable --now sendcast
rm -rf ~/.config/systemd/user/sendcast.service ~/.config/systemd/user/sendcast.service.d ~/.local/bin/sendcast
systemctl --user daemon-reload
rm -rf ~/.config/sendcast ~/.local/share/sendcast   # deletes every post, account and media file
```

System install:

```sh
sudo systemctl disable --now sendcast
sudo rm /etc/systemd/system/sendcast.service /usr/local/bin/sendcast /etc/sendcast.env
sudo rm -rf /var/lib/private/sendcast   # deletes every post, account and media file
```

Either way, `sudo tailscale serve reset` removes the tailnet address; check `tailscale serve status` first if Serve publishes anything else.
