<div align="center">

<img src="icons/logo-128.png" width="72" alt="JERP" />

# JERP server guide

Installing and looking after the JERP company server for your team.

<table><tr><td align="center">&nbsp;<a href="../README.md">🏠 Overview</a>&nbsp;</td><td align="center">&nbsp;<a href="GUIDE.md">📘 User guide</a>&nbsp;</td><td align="center">&nbsp;<b>🖥️ Server guide</b>&nbsp;</td></tr></table>

</div>

This guide is for the person who installs and looks after the JERP company server: the IT person or administrator of a small company. You need basic Docker knowledge; you do not need to know the JERP code.

For using JERP itself (sales, finance, HR and so on) see the [user guide](GUIDE.md). The short version of this page is in the README under [Option B: Company server for your team](../README.md#option-b-company-server-for-your-team-docker).

## 📑 Contents

1. [What it is & requirements](#-what-it-is--requirements)
2. [First install](#-first-install)
3. [HTTPS](#-https)
4. [Updating to a new version](#-updating-to-a-new-version)
5. [Backups and restore](#-backups-and-restore)
6. [Users, roles and sessions](#-users-roles-and-sessions)
7. [Monitoring](#-monitoring)
8. [How it behaves when something fails](#-how-it-behaves-when-something-fails)
9. [Sizing and performance](#-sizing-and-performance)
10. [Troubleshooting](#-troubleshooting)
11. [Settings reference](#-settings-reference)
12. [Testing a server](#-testing-a-server)

---

## 💡 What it is & requirements

The company server gives your whole team **one shared company database**. People open JERP in their browser (or connect the desktop app), sign in with their own account and see each other's changes within seconds. It is the same ERP, CRM and HR engine as the desktop app, with the data in PostgreSQL.

`docker compose` starts these containers:

| Service | What it does |
|---|---|
| `db` | PostgreSQL 17. The data lives in the Docker volume `jerp-db` |
| `app` | The JERP server: serves the web app and answers its requests (port 8080 inside) |
| `https` | Optional (profile `https`): Caddy as the HTTPS front door, with automatic certificates |
| `backup` | Writes a full copy of the database to `./backups` every night and at each start |

**You need:**

- A Linux server (or any machine) with **Docker** and the **Docker Compose** plugin.
- The JERP repository (for `docker-compose.yml`, `.env.example` and `docker/backup.sh`), cloned or downloaded.
- For HTTPS: a domain name whose DNS points at the server, and ports **80** and **443** reachable from the internet (needed to obtain certificates).
- Enough memory for your company's data: the server keeps the company data in memory and reads it from PostgreSQL at start-up.

---

## 🚀 First install

**1. Create the settings file.**

```sh
cp .env.example .env
```

Open `.env` and set at least:

```sh
POSTGRES_PASSWORD=a-long-random-database-password
JERP_ADMIN_PASSWORD=a-long-admin-password    # at least 10 characters
JERP_DOMAIN=jerp.example.com                 # your domain, for HTTPS
JERP_TIMEZONE=Europe/Berlin                  # time zone of the nightly backup
```

`.env` holds passwords: keep it private and never commit it.

**2. Start.**

```sh
docker compose --profile https up -d --build   # recommended: with HTTPS for your domain
# or
docker compose up -d --build                   # without HTTPS: only reachable on this machine
```

The first build compiles JERP and takes a while. To skip building, use a ready-made image (see [Updating](#-updating-to-a-new-version)).

**3. Sign in.** Open **https://&lt;your domain&gt;** (or **http://localhost:8080** without HTTPS) and sign in as **admin** with your `JERP_ADMIN_PASSWORD`. Then create your colleagues' accounts under **Users & roles**.

**Production safeguards.** `JERP_MODE=production` is the default. In production the server refuses to start:

- on a new, empty database without `JERP_ADMIN_PASSWORD`, or with one shorter than 10 characters,
- with `JERP_START=demo` (demo data is for trying JERP out only),
- while the user `admin` still has the password `admin`.

While it runs in production, **Load demo data** on the Data & backup page is refused too, because it would replace the company's data.

`JERP_ADMIN_PASSWORD` is only used on the very first start, when the database is empty. Later password changes are made in the app (**Users & roles → Set password**).

**Trying it out with demo data.** Set `JERP_MODE=development` and `JERP_START=demo` on an empty database, then sign in with the [demo accounts](../README.md#-demo-accounts) (`admin` / `admin`). Never use development mode for real data. To switch from a trial to real use, remove the trial data first (`docker compose down -v` deletes the database).

---

## 🔒 HTTPS

The `https` profile adds Caddy in front of JERP. It obtains and renews certificates (Let's Encrypt) for `JERP_DOMAIN` by itself.

```sh
# .env
JERP_DOMAIN=jerp.example.com
```

```sh
docker compose --profile https up -d
```

Checklist:

- The domain's DNS record points at this server.
- Ports 80 and 443 are open in the firewall.
- `docker compose logs https` shows the certificate being obtained.

Always include `--profile https` in later `up` commands too, or the HTTPS container is not started.

**Without HTTPS.** By default the `app` port is bound to `127.0.0.1`, so JERP is only reachable on the server itself. On a trusted internal network only, you can open it to other machines without HTTPS:

```sh
# .env (trusted network only: passwords and cookies travel unencrypted)
JERP_BIND=0.0.0.0
JERP_SECURE_COOKIE=0
```

People then open `http://<server name>:8080`. In production, sign-in cookies are sent over HTTPS only, which is why `JERP_SECURE_COOKIE=0` is needed here. The server logs a warning when it runs this way.

You can also put JERP behind your own reverse proxy instead of the bundled Caddy: forward everything to the `app` container on port 8080.

---

## 🔄 Updating to a new version

**1. Take a backup first.** The automatic backup runs at each start, but take one on purpose right before an update:

```sh
docker compose exec -T db pg_dump -U jerp --format=custom jerp > backups/before-update.dump
```

**2a. Building from source:** get the new version of the repository, then rebuild.

```sh
git pull
docker compose --profile https up -d --build
```

**2b. Using the released image:** each release publishes a server image to GitHub Container Registry. Set it in `.env`:

```sh
JERP_IMAGE=ghcr.io/jmazyar/jerp-server:latest    # or a fixed version, e.g. :1.2.0
```

```sh
docker compose pull app
docker compose --profile https up -d
```

`latest` follows real releases (not pre-releases). A fixed version number lets you decide when to update.

**What happens on start.** The server upgrades the database tables and the stored data to the new format by itself. Backups made by older versions are upgraded too when you import them. You do not need to run any migration commands.

**Check:** `curl http://localhost:8080/version` shows the program version and the data format version. Everyone signs in again after the restart.

**Going back.** A backup made by a newer version is refused by an older one. If you need to return to the previous version, restore the backup you took in step 1.

---

## 💾 Backups and restore

### Automatic backups

The `backup` service writes a full copy of the database to `./backups` next to `docker-compose.yml`:

- at each start of the service, and every day at `JERP_BACKUP_AT` (default `02:30`) in `JERP_TIMEZONE` (default `UTC`),
- as `jerp-YYYY-MM-DD_HHMM.dump` (PostgreSQL custom format, `pg_dump`),
- and deletes backups older than `JERP_BACKUP_DAYS` (default 14).

```sh
# .env
JERP_BACKUP_AT=02:30
JERP_BACKUP_DAYS=14
JERP_TIMEZONE=Europe/Berlin
```

Check that it works: `docker compose logs backup` shows `backup written: ...` or `BACKUP FAILED`.

> ⚠️ A backup on the same machine does not protect you against losing the machine. Copy `./backups` somewhere else as well (another disk, encrypted cloud storage), for example with a nightly `rsync` or your usual backup tool.

### Restoring a backup

```sh
docker compose stop app
docker compose exec -T db dropdb -U jerp jerp
docker compose exec -T db createdb -U jerp jerp
docker compose exec -T db pg_restore -U jerp -d jerp < backups/jerp-2026-12-14_0230.dump
docker compose start app
```

Stop `app` first: it holds the database while running. After the restore everyone signs in again.

**Test a restore now and then**, for example into a scratch database, without touching the live one:

```sh
docker compose exec -T db createdb -U jerp restore_test
docker compose exec -T db pg_restore -U jerp -d restore_test < backups/jerp-2026-12-14_0230.dump
docker compose exec -T db dropdb -U jerp restore_test
```

For point-in-time recovery (going back to any minute), run PostgreSQL with WAL archiving, for example with pgBackRest, or use a managed PostgreSQL service.

### Export and Import backup in the app

Administrators also have **Data & backup → Export backup** and **Import backup** in the app:

- **Export backup** downloads the whole company as one JSON file. It works with every JERP edition, so you can move data between the desktop app and the server in either direction.
- **Import backup** replaces all company data with the file, after a confirmation. Backups from older versions are upgraded on the way in; backups from a newer version are refused.
- **Importing signs everyone out.** All sessions end, and people sign in again with the accounts in the backup.
- Large files are accepted up to `JERP_MAX_REQUEST_MB` (default 256 MB). Raise it if a big company's backup is refused.

---

## 👥 Users, roles and sessions

- Create accounts under **Users & roles → New**. New users get the password `welcome`; ask them to change it, or set one with **Set password**.
- Each role (Administrator, Manager, Accountant, Sales, Purchasing, Warehouse, HR, Recruiter, Employee, Support) sees only its modules. The server checks permissions for every request, not only the screen.
- Passwords are stored as salted hashes. Wrong passwords are slowed down.

**Sessions.** Sign-in is kept in a secure, HttpOnly cookie. A session ends:

| When | Who signs in again |
|---|---|
| No activity for `JERP_SESSION_MINUTES` (default 30). An idle screen signs itself out and clears the data from the screen | that person |
| The user's password is changed, or the user is deactivated | that person |
| A backup is imported or restored, or the demo data is loaded | everybody |
| The server restarts (update, `docker compose restart`, reboot) | everybody |

```sh
# .env: sign out after 60 idle minutes
JERP_SESSION_MINUTES=60
```

**Forgot the admin password?** Another administrator can set a new one under **Users & roles**. If there is none, restore a backup.

---

## 📈 Monitoring

### Health endpoints

| Endpoint | Answer |
|---|---|
| `GET /health/live` | `200 live` while the process runs |
| `GET /health/ready` | `200 ready` when the database answers and data is served; `503 not ready` otherwise (for example during maintenance) |
| `GET /version` | JSON with `version` (program) and `schema_version` (data format) |
| `GET /metrics` | Counts for Prometheus or any compatible tool |

The `app` container uses `/health/ready` as its Docker health check, so `docker compose ps` shows `healthy` or `unhealthy`.

```sh
curl -s http://localhost:8080/health/ready
curl -s http://localhost:8080/version
```

### Metrics

`/metrics` holds counts only: no names, no amounts, no record contents. To keep it private, set a token:

```sh
# .env
JERP_METRICS_TOKEN=a-long-random-token
```

```sh
curl -s -H "Authorization: Bearer a-long-random-token" http://localhost:8080/metrics
```

| Metric | Type | Meaning |
|---|---|---|
| `jerp_up` | gauge | 1 when data is served, 0 in maintenance |
| `jerp_database_reachable` | gauge | 1 when PostgreSQL answers |
| `jerp_sessions` | gauge | Signed-in sessions |
| `jerp_records` | gauge | Stored records |
| `jerp_revision` | gauge | Revision of the latest saved change (unix milliseconds) |
| `jerp_uptime_seconds` | gauge | Seconds since the server started |
| `jerp_commands_total{result=...}` | counter | Commands by result: `ok`, `conflict` (409), `refused` (4xx), `failed` (5xx) |
| `jerp_command_duration_seconds` | histogram | Time to run and save a command, including waiting for the one before |
| `jerp_replayed_requests_total` | counter | Commands sent again (same request id) and answered from the first result |
| `jerp_sign_ins_total` | counter | Successful sign-ins |
| `jerp_failed_sign_ins_total` | counter | Sign-ins with a wrong username or password |
| `jerp_maintenance_total` | counter | Times the server paused because the database could not confirm a save |

Useful alerts: `jerp_up == 0` or `jerp_database_reachable == 0` for more than a minute; a rising `jerp_commands_total{result="failed"}`; a burst of `jerp_failed_sign_ins_total`.

### Logs

```sh
docker compose logs -f app       # the JERP server
docker compose logs backup       # backups
docker compose logs https        # certificates and HTTPS
```

The server writes one line per command with its name, user id, result and duration, plus sign-ins, failed sign-ins and database problems. Amounts, names and passwords are never logged. For log collectors, switch to JSON lines:

```sh
# .env
JERP_LOG=json
```

---

## 🛡 How it behaves when something fails

**The database goes away.** If saving fails, the change is taken back and the person sees an error; nothing unsaved is ever shown. If the server cannot tell whether a change was saved, it pauses: it stops serving data, `/health/ready` reports `503`, `jerp_up` becomes 0 and people see *"JERP is paused because the company database cannot be reached ..."*. Every few seconds it tries to read the database again and **continues by itself** as soon as it can (log: `database is back; serving data again`). Nobody needs to restart anything. At start-up the server waits up to about a minute for the database. A database that stops answering (for example a network cut) counts as gone after 20 seconds instead of leaving people waiting. If a backup was being restored at that moment, everybody signs in again once the data is back.

**A second server on the same database.** Only one JERP server may use a company database at a time (it holds a PostgreSQL advisory lock). A second one refuses to start with *"Another JERP server is already using this database."* To move the server, stop the old one first.

**Two people edit the same record.** Every saved change gets a revision number. If someone saves a record that a colleague changed after they opened it, the save is refused (counted as `conflict`) instead of overwriting the colleague's work. The person reopens the record and repeats their change.

**A lost connection.** Every command carries a request id. If the browser sends a command again after a dropped connection, the server returns the first result instead of booking a payment, payroll run or posting twice.

**A crash or power cut.** Each change is written in one transaction: completely or not at all.

---

## ⚡ Sizing and performance

- **Tested with 50 people working at the same time** on one server (see `load.py` under [Testing a server](#-testing-a-server)).
- **Large companies work:** a company with 100,000 invoices has been tested.
- **The first sign-in on a screen downloads the whole company once** (what that role may see). After that only the changes are sent, so the first sign-in of the day takes longest and everything after is quick.
- **Replies are gzip-compressed**, so the data and the web app travel at a fraction of their size.
- Changes are saved one at a time (so nobody writes over half of someone else's change), while reading runs side by side.
- **Large backups** can be imported up to `JERP_MAX_REQUEST_MB` (default 256 MB).
- Run PostgreSQL on a disk with enough free space for the database plus `JERP_BACKUP_DAYS` days of backups.

---

## 🔧 Troubleshooting

| Problem | What to do |
|---|---|
| `app` stops with *"Set JERP_ADMIN_PASSWORD (at least 10 characters) ..."* | Set `JERP_ADMIN_PASSWORD` in `.env` (10 or more characters) and start again. Only needed on the first start |
| *"JERP_ADMIN_PASSWORD must have at least 10 characters"* | Use a longer password |
| *"Demo data is only for trying JERP out ..."* | `JERP_START=demo` needs `JERP_MODE=development`. For real use set `JERP_START=empty` |
| *"The user 'admin' still has the password 'admin' ..."* | Start once with `JERP_MODE=development`, sign in, change the admin password, set `JERP_MODE=production` and restart |
| *"Another JERP server is already using this database"* | Another JERP server runs on the same database. Stop it (`docker ps`), then start this one |
| `docker compose up` says *"Set POSTGRES_PASSWORD in .env"* | Create `.env` from `.env.example` next to `docker-compose.yml` |
| `app` keeps restarting or is `unhealthy` | `docker compose logs app` shows the reason on the last lines |
| The site is not reachable from other computers | Without the `https` profile JERP listens on `127.0.0.1` only. Use HTTPS, or on a trusted network set `JERP_BIND=0.0.0.0` and `JERP_SECURE_COOKIE=0` |
| No certificate / browser warns about HTTPS | Check DNS points at the server, ports 80 and 443 are open, `JERP_DOMAIN` is right, and read `docker compose logs https` |
| Sign-in works but people are signed out at once, over plain HTTP | Production cookies need HTTPS. Use HTTPS, or `JERP_SECURE_COOKIE=0` on a trusted network |
| *"JERP is paused because the company database cannot be reached"* | Check `docker compose ps db` and `docker compose logs db` (disk full? container stopped?). JERP continues by itself when the database is back |
| Everybody was signed out | Normal after a restart, an update or a restored/imported backup |
| Import of a large backup fails | Raise `JERP_MAX_REQUEST_MB` and restart `app`. If behind your own proxy, raise its upload limit too |
| *"This backup was made by a newer version of JERP"* | Update the server first, then import |
| No new files in `./backups` | `docker compose logs backup`. Check `JERP_BACKUP_AT`, `JERP_TIMEZONE` and free disk space |
| `/metrics` answers 401 | Send `Authorization: Bearer <JERP_METRICS_TOKEN>` |

---

## ⚙️ Settings reference

Set these in `.env` next to `docker-compose.yml`, then run `docker compose --profile https up -d` again.

| Setting | Meaning | Default |
|---|---|---|
| `POSTGRES_PASSWORD` | Password of the database (only used between the containers). Required | |
| `JERP_ADMIN_PASSWORD` | Password of `admin` on the first start of an empty database. Required in production, at least 10 characters | |
| `JERP_DOMAIN` | Your domain for HTTPS (profile `https`) | `localhost` |
| `JERP_MODE` | `production` or `development` (allows demo data, `admin/admin` and plain HTTP) | `production` |
| `JERP_START` | First start with `empty` (only the administrator) or `demo` (development only) | `empty` |
| `JERP_SESSION_MINUTES` | Sign out after this many minutes without activity | `30` |
| `JERP_SECURE_COOKIE` | `1`: the sign-in cookie is sent over HTTPS only. `0` for plain HTTP on a trusted network | `1` in production, `0` in development |
| `JERP_BIND` | Address the `app` port is published on. `0.0.0.0` for all networks | `127.0.0.1` |
| `JERP_PORT` | Port the `app` is published on | `8080` |
| `JERP_BACKUP_AT` | Time of the daily backup | `02:30` |
| `JERP_BACKUP_DAYS` | Days to keep backups | `14` |
| `JERP_TIMEZONE` | Time zone of the backup schedule, e.g. `Europe/Berlin` | `UTC` |
| `JERP_IMAGE` | A released image instead of building, e.g. `ghcr.io/jmazyar/jerp-server:1.2.0` | `jerp-server` (built locally) |
| `JERP_LOG` | `json` for JSON log lines, `text` otherwise | `text` |
| `JERP_METRICS_TOKEN` | If set, `/metrics` needs `Authorization: Bearer <token>` | open |
| `JERP_MAX_REQUEST_MB` | Largest request in MB, e.g. a backup being imported | `256` |

Set inside the container by `docker-compose.yml` and the image; change them only if you run the server without the compose file:

| Setting | Meaning | Default |
|---|---|---|
| `DATABASE_URL` | PostgreSQL connection, e.g. `postgres://jerp:secret@db:5432/jerp` | required |
| `JERP_LISTEN` | Address and port the server listens on | `0.0.0.0:8080` |
| `JERP_WEB_DIR` | Folder with the built web app | `/app/web` in the image |

**Everyday commands:**

```sh
docker compose ps                         # what is running, healthy or not
docker compose logs -f app                # follow the server log
docker compose restart app                # restart JERP (everyone signs in again)
docker compose down                       # stop; data and backups are kept
docker compose down -v --rmi all          # remove everything, INCLUDING THE DATA
```

---

## 🧪 Testing a server

The repository has test scripts in `server/tests/` that run against a live server. They need a **test server** started with `JERP_MODE=development` and `JERP_START=demo` on an empty database, and they change its data: never point them at your real company.

Start a separate test stack next to (not instead of) your real one:

```sh
printf 'POSTGRES_PASSWORD=local-test-db\nJERP_MODE=development\nJERP_START=demo\nJERP_PORT=8081\n' > test.env
docker compose -p jerp-test --env-file test.env up -d --build --wait db app
```

| Script | What it checks | Run |
|---|---|---|
| `multi_user.py` | Several people at once: sign-in, permissions, conflicting edits refused, repeated requests, colleagues' changes | `python3 server/tests/multi_user.py http://localhost:8081` |
| `browser.py` | The real web app in Chromium: sign-in, two people editing one record, period closing, idle sign-out, no crashes | in the Playwright image, see below |
| `upgrade.py` | A database written by an older server still works after updating | `before` on the old server, then `after` on the new one |
| `load.py` | Many simultaneous users, optionally with a large company | `python3 server/tests/load.py http://localhost:8081 --users 50 --seconds 60` |

`multi_user.py`, `upgrade.py` and `load.py` need only Python 3 (standard library). Run them from the repository folder.

**More `multi_user.py` checks** are switched on with shell commands in environment variables: `RESTART_CMD` (restart the server), `DB_STOP_CMD` and `DB_START_CMD` (database outage and recovery), `SECOND_SERVER_CMD` (a second server must refuse to start), and `IDLE_SECONDS` (the server's `JERP_SESSION_MINUTES` in seconds, to test idle sign-out).

**Browser tests**, with nothing installed on the host:

```sh
docker run --rm --network jerp-test_default -v "$PWD/server/tests:/tests:ro" mcr.microsoft.com/playwright/python:v1.49.1-noble \
  sh -c "pip install -q --break-system-packages playwright==1.49.1 && python3 /tests/browser.py http://app:8080"
```

**Upgrade test:** start the older version on an empty test database and run `python3 server/tests/upgrade.py before http://localhost:8081`; stop it, start the new version on the same database and run `python3 server/tests/upgrade.py after http://localhost:8081`.

**Load test with a large company:** `--invoices 100000` first imports a backup grown to that many extra invoices, then runs the same test. The script fails if any request fails or the slowest 5 % take too long.

Clean up afterwards:

```sh
docker compose -p jerp-test --env-file test.env down -v
```
