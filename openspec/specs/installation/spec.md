# installation Specification

## Purpose

Defines how Sendcast is installed and kept running on a machine. It covers a no-sudo user install as the default and a hardened system install as an explicit choice, with the installer always saying what it will do first.

## Requirements

### Requirement: The default install needs no sudo
Run by a regular user without flags, the installer SHALL install the binary, the service and the settings under that user's home, and SHALL NOT invoke sudo or write outside the home directory.

#### Scenario: Plain install as a regular user
- **WHEN** a regular user runs the installer without flags on Linux with systemd
- **THEN** the binary is in `~/.local/bin`, a user unit is in `~/.config/systemd/user`, the service is running, and sudo was never invoked

#### Scenario: Binary folder not on PATH
- **WHEN** the install folder is not on the user's PATH
- **THEN** the installer prints the line to add it to PATH

### Requirement: The user service survives logout and reboot
The user install SHALL enable lingering for the user, so the service starts at boot and keeps running with nobody logged in. If lingering cannot be enabled without a password, the install SHALL still complete and SHALL print the command that enables lingering and what happens without it.

#### Scenario: Lingering allowed
- **WHEN** lingering can be enabled without a password
- **THEN** the installer enables it and reports that the service starts at boot

#### Scenario: Lingering refused
- **WHEN** enabling lingering fails
- **THEN** the service is still installed and running, and the installer prints `sudo loginctl enable-linger <user>` and says that without it the service stops at logout and does not start at boot

### Requirement: The system install is an explicit, explained choice
With `--system`, the installer SHALL install the hardened system service. Before its first sudo step, it SHALL explain why sudo is needed: Sendcast runs as its own user, so other programs of the person cannot read its secrets, and it is sandboxed away from their files.

#### Scenario: System install
- **WHEN** a user runs the installer with `--system`
- **THEN** it prints why sudo is needed, asks for confirmation, and installs the system unit, which runs Sendcast as a dynamic user with a sandbox

### Requirement: The installer shows its plan before acting
Before writing anything, the installer SHALL print every file it will write and every service command it will run. It SHALL ask for confirmation before any step that needs sudo, reading the answer from the terminal even when the script comes in through a pipe. `--yes` SHALL skip the question; `--dry-run` SHALL print the plan and change nothing.

#### Scenario: Dry run
- **WHEN** the installer runs with `--dry-run`
- **THEN** it prints the plan and exits without writing a file or running a service command

#### Scenario: Sudo step without a terminal
- **WHEN** a step needs sudo, no terminal is available and `--yes` was not given
- **THEN** the installer stops before that step and says to rerun with `--yes`

#### Scenario: User install needs no question
- **WHEN** a plain user install runs
- **THEN** the installer prints its plan and proceeds without asking

### Requirement: The installer never switches modes silently
The installer SHALL use system mode when it runs as root or when a system install of Sendcast already exists, and SHALL say which mode it chose and why. It SHALL refuse to install a user service while a system service exists, and point to the migration guide. `--service` SHALL keep working and mean "install the service in the chosen mode".

#### Scenario: Upgrade of a system install
- **WHEN** the installer runs without flags on a machine that has the system unit
- **THEN** it upgrades the system install, says it did so because one exists, and leaves the data in place

#### Scenario: Asking for a user service over a system one
- **WHEN** the installer is asked for user mode on a machine that has the system unit
- **THEN** it changes nothing and points to the migration steps in the install guide

### Requirement: The installer is one reviewable file
The installer SHALL be a single script that contains every unit file it installs, and SHALL download nothing but the release binary and its checksum. A truncated download of the script SHALL run nothing.

#### Scenario: Unit matches the version
- **WHEN** the installer runs with `--version v0.2.0`
- **THEN** the unit it installs is the one embedded in that script, and no other file is fetched from the repository

#### Scenario: Truncated script
- **WHEN** the script is cut off partway through the download
- **THEN** the shell runs none of its steps

### Requirement: The service unit points at the installed binary
The installed unit SHALL start the binary from the folder it was installed into.

#### Scenario: Custom binary folder
- **WHEN** the installer runs with `SENDCAST_BIN_DIR=/opt/bin` and installs a service
- **THEN** the unit starts `/opt/bin/sendcast`

### Requirement: The user service is sandboxed as far as the machine allows
The user unit SHALL apply the sandbox settings that work without privileges. The installer SHALL add the file-system isolation, which hides the rest of the home folder, only after checking that it works on this machine. It SHALL report which level the service got.

#### Scenario: Isolation available
- **WHEN** the machine supports unprivileged user namespaces for user services
- **THEN** the service runs with the home folder hidden except its own data folder, and the installer reports full isolation

#### Scenario: Isolation unavailable
- **WHEN** that check fails
- **THEN** the service still starts with the basic sandbox, and the installer says the home folder is not hidden and that `--system` gives full isolation

### Requirement: Install works without a user service manager
When the user's service manager cannot be reached, the installer SHALL install the binary, SHALL NOT fail half-way, and SHALL say how to start Sendcast by hand or with `--system`.

#### Scenario: No user bus
- **WHEN** `systemctl --user` cannot connect, for example after `su` or in a container
- **THEN** the binary is installed and the installer prints `sendcast serve` and the `--system` alternative
