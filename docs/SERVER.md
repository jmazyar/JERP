<div align="center">

<img src="icons/logo-128.png" width="72" alt="JERP" />

# JERP server guide

Installing and looking after the JERP company server for your team.

<p>
<a href="../README.md"><img src="buttons/tab-overview.svg" height="36" alt="Overview"/></a>&nbsp;
<a href="GUIDE.md"><img src="buttons/tab-user-guide.svg" height="36" alt="User guide"/></a>&nbsp;
<a href="SERVER.md"><img src="buttons/tab-server-guide-active.svg" height="36" alt="Server guide (this page)"/></a>
</p>

</div>

This guide is for the person who installs and looks after the JERP company server: the IT person or administrator of a small company. You need basic Docker knowledge; you do not need to know the JERP code.

For using JERP itself (sales, finance, HR and so on) see the [user guide](GUIDE.md). The short version of this page is in the README under [Option B: Company server for your team](../README.md#option-b-company-server-for-your-team-docker).

## 📑 Contents

1. [What it is & requirements](#-what-it-is--requirements)
2. [First install](#-first-install)
3. [HTTPS](#-https)
4. [Several companies](#-several-companies)
5. [Updating to a new version](#-updating-to-a-new-version)
6. [Backups and restore](#-backups-and-restore)
7. [Users, roles and sessions](#-users-roles-and-sessions)
8. [E-mail](#-e-mail)
9. [Daily jobs](#-daily-jobs)
10. [Connecting other systems](#-connecting-other-systems)
11. [Monitoring](#-monitoring)
12. [How it behaves when something fails](#-how-it-behaves-when-something-fails)
13. [Sizing and performance](#-sizing-and-performance)
14. [Troubleshooting](#-troubleshooting)
15. [Settings reference](#-settings-reference)
16. [Testing a server](#-testing-a-server)

---

## 💡 What it is & requirements

The company server gives your whole team **one shared company database**. People open JERP in their browser (or [connect the desktop or mobile app](guide/administration.md#connect-the-app-to-the-company-server)), sign in with their own account and see each other's changes within seconds. It is the same ERP, CRM and HR engine as the desktop app, with the data in PostgreSQL.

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

While it runs in production, **Reset demo company** on the Data & backup page is refused too, because it would replace the company's data.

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

## 🏢 Several companies

A JERP server holds one company. For each further company, set up a server of its own, as described above: its own machine, domain, database, backups, users, logo and settings. Nothing is shared between them, so each company can be updated, backed up and restored on its own.

---

## 🔄 Updating to a new version

**1. Take a backup first.** The automatic backup runs at each start, but take one on purpose right before an update:

```sh
docker compose exec -T db pg_dump -U jerp --format=custom jerp > backups/before-update.dump
```

**2a. Building from source:** get the newest code of the repository, then rebuild.

```sh
git pull
docker compose --profile https up -d --build
```

**2b. Using the released image:** the release publishes a server image to GitHub Container Registry. Set it in `.env`:

```sh
JERP_IMAGE=ghcr.io/jmazyar/jerp-server:latest
```

```sh
docker compose pull app
docker compose --profile https up -d
```

There is one release, and no version numbers: `latest` is always the newest build, and older images are not kept. You decide when to update by when you run these two commands.

**What happens on start.** The server updates its database tables by itself. You do not need to run any migration commands. JERP is new, so no data format upgrades exist yet; when a later build changes the format, it will upgrade the stored data and imported backups on start the same way.

**Check:** `curl http://localhost:8080/version` shows when the program was built and the data format version; so does the server console. People stay signed in across the restart.

**Going back.** A backup made by a newer build is refused by an older one. Older images are not kept: to return to an earlier build, build the server from an earlier commit of the repository (step 2a, after `git checkout <commit>`) and restore the backup you took in step 1.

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

Each dump is checked right after it is written: `pg_restore --list` must be able to read it. A readable dump gets a marker file `<name>.ok`, and the **Server console** shows it as **Verified**. An unreadable one gets `<name>.bad`. Check the result with `docker compose logs backup`: it shows `backup written and checked: ...`, or `BACKUP FAILED` or `BACKUP CHECK FAILED`.

**JERP backups made by the server.** The JERP server also writes *portable* backups into the same folder: `jerp-YYYY-MM-DDTHH-MM-SS.json.gz` holds the whole company in the same format as **Export backup**. It writes one every day at `JERP_BACKUP_EXPORT_AT` in `JERP_TIMEZONE` (default `02:30`; set it empty or `off` to switch this off) and keeps the newest `JERP_BACKUP_EXPORT_KEEP` of these automatic ones (default 14). An administrator can also make one at any time in the Server console. Those manual backups and the *Before restore* safety backups are never deleted automatically: remove old ones by hand. The files contain password hashes and are readable only by the server's user.

The `backup` service makes `./backups` writable for the server (user id 10001). If you run the server without that service, give the folder to that user yourself: `sudo chown 10001 backups`.

**Uploaded documents in backups.** The contents of uploaded documents (CVs, certificates, scanned bills) are stored in the company database, in the table `files`, so every database dump of the `backup` service contains them and a restore brings them back. *JERP backups* (`.json.gz` and **Export backup**) contain the list of documents, but not their contents: they stay small enough to move between editions. After restoring a JERP backup on the same server, the documents can still be downloaded as long as their contents were not deleted in the meantime; on another server or in the desktop app they are listed, and downloading them says that the file is not there. Keep the database dumps if you need the files.

> ⚠️ A backup on the same machine does not protect you against losing the machine. Copy `./backups` somewhere else as well (another disk, encrypted cloud storage), for example with a nightly `rsync` or your usual backup tool.

### Restoring a backup

**From the app (JERP backups).** Open **Administration → Server console → Backups**.

1. Optional: click **Verify**. JERP reads the backup separately from the live data, checks it with the same validation as a restore and runs the data integrity check on it. The backup is marked **Verified** when it can be restored; the result also shows the number of records and critical integrity findings.
2. Click **Restore**. JERP verifies the backup again, then writes a safety backup of the current data, listed as *Before restore*. If the backup fails the checks, or the safety backup cannot be written, nothing changes.
3. Everyone, including you, signs in again.

**Import backup** and **Start fresh** on the Data & backup page do *not* write a safety backup on the server: click **Create backup now** first.

**Database dumps** (`*.dump`) are restored by hand:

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
- **Import backup** replaces all company data with the file, after a confirmation. Backups from a newer version are refused.
- **Importing signs everyone out.** All sessions end, and people sign in again with the accounts in the backup.
- **A safety backup comes first.** Before **Import backup**, **Reset demo company** or **Start fresh** replaces the data, the server writes a JERP backup of the data from before, noted *Before import*, *Before demo reset* or *Before start fresh* (a restore from the Server console writes *Before restore*). If it cannot be written, nothing is replaced. These backups are not deleted automatically: remove old ones from the backup folder when you no longer need them.
- Large files are accepted up to `JERP_MAX_REQUEST_MB` (default 256 MB). Raise it if a big company's backup is refused.
- A JERP backup holds the list of uploaded documents, not their contents (see *Uploaded documents in backups* above). Importing or restoring one deletes the contents of documents that are no longer in the data.

---

## 👥 Users, roles and sessions

- Create accounts under **Users & roles → New**. A new user cannot sign in until you give them a password with **Set password** (at least 8 characters); ask them to change it afterwards.
- Each role (Administrator, Manager, Accountant, Sales, Purchasing, Warehouse, HR, Recruiter, Employee, Support) sees only its modules; *Customer* accounts of the customer portal see only their customer's documents, *Supplier* accounts of the supplier portal only their vendor's (see below). The server checks permissions for every request, not only the screen, and sends each user only the records their role may see. Without signing in, it sends only the published jobs, their departments' names, and the company name, currency, careers texts and look (logo, colors, document layout, careers header picture).
- Passwords are stored as Argon2id hashes. Wrong passwords are slowed down, and after 10 for the same name from the same address (or 100 from anywhere) within 15 minutes that name has to wait. Restarting `app` ends the wait.

**Sessions.** Sign-in is kept in a secure, HttpOnly cookie. A session ends:

| When | Who signs in again |
|---|---|
| No activity for `JERP_SESSION_MINUTES` (default 30). An idle screen signs itself out and clears the data from the screen | that person |
| The user's password is changed, or the user is deactivated | that person |
| A backup is imported or restored, or the demo data is loaded | everybody |
| An administrator ends it (**Server console → Sign out**) | that person |

Sessions are kept in the database too (only a fingerprint of the cookie), so a restart of the server (update, `docker compose restart`, reboot) does **not** sign anybody out, as long as they come back within `JERP_SESSION_MINUTES`.

```sh
# .env: sign out after 60 idle minutes
JERP_SESSION_MINUTES=60
```

**Password rules** (**Administration → Company settings → Passwords and sign-in**): the shortest password (8 to 128 characters, default 8), whether passwords need upper and lower case letters and a digit, and after how many days a password has to be changed (0: never). Someone whose password is too old can still sign in and read, but must choose a new one before changing anything.

**Two-factor sign-in.** Everybody can switch it on for themselves (account menu → **Two-factor sign-in**): they scan a QR code with an authenticator app, enter a code, and get 10 recovery codes (each works once) for a lost phone. The company can require it for **administrators**, for **finance and HR** (administrators, managers, accountants and HR) or for **everyone**; people of those roles who have not set it up yet are asked to before they can change anything. Codes follow RFC 6238 (6 digits, 30 seconds, a minute of clock difference allowed), and a code works only once. **Server console → Two-factor sign-in** lists who uses it and resets it after a lost phone (check first that it is really them). The secrets are kept in the server's own table `mfa`, not in backups: after restoring a backup on a new server, people set it up again.

**Forgot password by e-mail** (off by default). With e-mail set up (see [E-mail](#-e-mail)) and **Company settings → Passwords and sign-in → Forgotten passwords by e-mail** switched on, the sign-in page offers *Forgot password?*. The person enters their username and gets a link to the address of their account; it works once and for 30 minutes (5 minutes to 24 hours, in the settings). The link points at `JERP_PUBLIC_URL` (default `https://<JERP_DOMAIN>`). The answer is the same whether the account exists or not, and an address may ask 30 times in 15 minutes. Accounts without an e-mail address, and everybody when it is off, ask an administrator.

**Forgot the admin password?** Another administrator can set a new one under **Users & roles**. If there is none, restore a backup.

**Customer portal.** Sales staff invite contacts of a customer from the customer's record (see the [user guide](guide/sales-and-crm.md#customer-portal)). Such an account has the role *Customer*, belongs to exactly one customer and has no password at first: the person chooses one with a link (`POST /api/portal_link`, sales staff only, never with an API token and never for a colleague's account). The link works once, for 7 days, and a new one ends the older ones; the server keeps only its fingerprint. With e-mail set up it goes to the account's address and is not shown to staff (so nobody else can sign in and accept a quotation in the customer's name); without e-mail it is shown to the staff member to pass on, starting with `JERP_PUBLIC_URL` when set. Signed in, the account gets only its customer's documents (also in the changes the app asks for), sends only the portal's own commands (accept or decline a shown quotation, open a request, ask for a return or a change of details, change its password), and reaches none of the staff endpoints (history, documents, backups, server console, API tokens). Its requests may be at most as large as signed-out ones. Inviting is limited too: each staff member makes at most 30 portal accounts an hour, and one customer gets at most 10 (`429` with the minutes to wait); the engine allows at most 50 accounts per customer. The daily number of requests is counted on the account by the portal commands themselves, so staff edits do not change it and undo takes it back.

**Supplier portal.** Purchasing staff invite people at a vendor from the vendor's record (see the [user guide](guide/purchasing-inventory-manufacturing.md#supplier-portal)). Such an account has the role *Supplier* and belongs to exactly one vendor; it chooses its password with a link exactly like a customer portal account (`POST /api/supplier_portal_link`, staff with purchasing only, never with an API token and never for a colleague's or a customer's account; a limited number an hour per staff member and per vendor; making the accounts is limited the same way, and a vendor has at most 50). Signed in, the account gets only its vendor's documents (requests for quotation sent to it with only its own entry, its quotes, purchase orders once sent, their goods receipts, its bills and their payments; no internal notes, accounts or costs), sends only the portal's own commands (quote, confirm an order or propose a delivery date, announce a shipment, send an invoice as a *draft* bill, ask for a change of details, change its password), at most 60 a day (counted on the account), attaches no documents and reaches none of the staff endpoints. Its requests may be at most as large as signed-out ones.

### Single sign-on (OpenID Connect)

People can sign in with the company's identity provider instead of a JERP password: any provider that speaks **OpenID Connect** (the authorization code flow with PKCE). The sign-in page then shows **Sign in with *name***.

1. At the provider, register a web application (a *confidential client*) with the redirect URI `https://<your address>/sso/callback` exactly, and the scopes `openid email profile`. If the provider can put the person's groups into the ID token, switch that on.
2. In `.env` (then `docker compose up -d`):

```sh
# .env
JERP_OIDC_ISSUER=https://login.example.com/realms/acme   # without /.well-known/openid-configuration
JERP_OIDC_CLIENT_ID=jerp
JERP_OIDC_CLIENT_SECRET=...
JERP_OIDC_NAME=Acme login                # the button: "Sign in with Acme login"
JERP_OIDC_DOMAINS=acme.example           # only these e-mail domains (recommended)
JERP_SSO_GROUP_ROLES=erp-admins=Admin;erp-finance=Accountant;erp-sales=Sales
```

3. Check **Server console → Single sign-on**: it shows the settings, **Test the provider** reads the provider's settings and keys, and below are the last sign-in, the last error and a log of sign-ins and provisioning.

**How a person is found.** The first time, by the e-mail address in the ID token: exactly one active staff account must have it, and the provider must not say the address is unconfirmed (`email_verified: false`). An administrator's account is matched by address only when the provider says the address is confirmed (`email_verified: true`). Portal accounts always keep password sign-in, whatever `JERP_OIDC_PASSWORD_SIGN_IN` says. JERP then remembers the person's identity at the provider (its *subject*) and finds them by it from then on, even when their address changes; another identity with the same address does not take the account over. Switched-off accounts and portal accounts (customers, suppliers) cannot sign in this way. With `JERP_OIDC_DOMAINS`, addresses of other domains are refused before anything else: set it, so that nobody with an account at the provider under a foreign domain is matched by address.

**New people** (`JERP_OIDC_CREATE_USERS=1`, off by default): someone without an account gets one on their first sign-in, with the role of their groups (`JERP_SSO_GROUP_ROLES`, the first matching pair wins, so list the strongest first) or else `JERP_OIDC_DEFAULT_ROLE`; with neither, they are refused. Without it, an administrator creates the account first (by hand or with [provisioning](#provisioning-scim)). The groups only decide the role of new accounts; change the role of existing people in **Users & roles** or by provisioning.

**Passwords and the second factor.** `JERP_OIDC_PASSWORD_SIGN_IN` decides who may still sign in with a password: `1` everyone (default), `admins` only administrators (recommended: a way in when the provider is down), `0` nobody. A session from single sign-on counts as confirmed by a second factor when the ID token says so (`amr` contains `mfa`, or a password together with a one-time code, a hardware key, a smart card, a fingerprint or the like), or always with `JERP_OIDC_TRUST_MFA=1` (when the provider enforces it itself). Otherwise a person who set up JERP's two-factor sign-in is asked for the code as usual, and the company's rule to require it still applies. Password rules (maximum age) do not apply to such sessions.

**What the server checks.** The provider's settings come from `<issuer>/.well-known/openid-configuration` (read again every hour) and must name the same issuer; its keys are read again when an unknown key appears (at most once a minute). Every ID token must be signed with one of them (RS256, RS384, RS512, PS256 or ES256; never `none` or a shared secret), come from the issuer, be meant for this client (`aud`, `azp`), be valid now (2 minutes of clock difference allowed) and carry the one-time `nonce` of this sign-in. `state`, `nonce` and the PKCE verifier are kept on the server for 10 minutes and work once; the answer must come back to the browser that started the sign-in (a short-lived `jerp_sso` cookie). Failed sign-ins are counted per address (30 in 15 minutes, then a wait), written to the server events and the log, and sessions are the same as with a password (same cookie, same idle time, **Sign out** in the Server console). The client secret is sent with HTTP Basic authentication, or in the request body if the provider only takes that.

**Limits.** Signing out of JERP ends the JERP session only, not the one at the provider. Sign-ins in progress are lost when the server restarts. The person then reads *Sign-in expired, please start again* and clicks the button once more. SAML is not supported: JERP does not verify XML signatures itself. With a SAML-only provider, put an OpenID Connect bridge in between (most identity servers can act as one).

### Provisioning (SCIM)

An identity provider can create, change and switch off accounts with **SCIM 2.0** at `https://<your address>/scim/v2` (Users and Groups). Create a token under **Server console → Single sign-on → SCIM tokens** and give the provider the address and the token (`jerp_scim_…`, shown once; it is used as `Authorization: Bearer <token>`). SCIM tokens work only for provisioning and API tokens never do.

- **Users**: `userName` becomes the username, `name` / `displayName` the full name, the primary (or work) e-mail the address, `active` switches the account on or off, `roles` (a role or a mapped group) the role. New accounts get `JERP_SCIM_DEFAULT_ROLE` (default `Employee`) and no password: they sign in with single sign-on, or an administrator sets one. `DELETE` **switches the account off** and never deletes it, so its history stays. Filters: `userName`, `emails` and `id` with `eq`.
- **Groups** are JERP's roles of staff: the group's `id` is the role (`Accountant`), its name the first group mapped to it in `JERP_SSO_GROUP_ROLES`. Adding a member gives them the role, removing them gives the default role. Groups cannot be created or deleted (`POST` with a known name adds the members; `DELETE` changes nothing). A person has exactly one role, so put each person in one mapped group only.
- **Administrators are left alone**: provisioning neither changes nor switches off administrators, nor makes anyone one, unless `JERP_SCIM_MANAGE_ADMINS=1`.
- A change is saved only if nobody changed the account in the app since the provider's request read it. Otherwise JERP works the change out once more from what is there now. If the account changed again, the answer is `412 Precondition Failed` and the provider sends the change again. A change in the app never gets lost this way.
- Every change is saved like one made in the app, in the audit log by `scim`; the provider's `externalId` is not stored (it finds people by `userName`). Bulk, sorting and `ETag`s are not supported. Wrong tokens count like failed sign-ins.

### Uploaded documents and job applications

People attach documents to records (a CV, a signed contract, a scanned bill), and applicants send their CV, cover letter and certificates with an application on the careers page.

- **Types**: PDF, DOC, DOCX, ODT, RTF, TXT, JPG and PNG. The server checks each file's contents, not only its name, and refuses anything else (web pages, SVG images, programs).
- **Sizes**: up to `JERP_MAX_FILE_MB` per file (default 10) and `JERP_MAX_UPLOAD_MB` per upload, e.g. one application with all its documents (default 25). If you run your own proxy in front of JERP, allow requests of about 1.4 × `JERP_MAX_UPLOAD_MB` (the files travel as base64).
- **Applications** (`POST /api/apply`) are the only uploads accepted without signing in, and only together with a valid application. Each address may send 30 of them within 15 minutes, and the server reads at most 4 applications at the same time.
- **Downloads** (`GET /files/<id>`) need a session, and the user's role must be allowed to see the record and the document (an employee's documents only HR, managers and the employee). Documents are always sent as a download (`Content-Disposition: attachment`, `X-Content-Type-Options: nosniff`, a sandboxing `Content-Security-Policy`) and never shown in the browser.
- **Stored** in the company database (table `files`, by their SHA-256 fingerprint, so a file sent twice is kept once). Deleting a document, its record, or anonymizing a candidate (by hand or by the retention rule) deletes the contents in the same transaction. See [Backups](#-backups-and-restore) for what the backups hold.

---

## ✉️ E-mail

With a mail server, JERP sends quotes, order confirmations, invoices, credit notes, payment reminders and purchase orders (the **E-mail …** action on the document, e.g. **E-mail invoice**), the daily notification e-mails and password links. Without one, nothing is sent and the app says so; everything else works.

```sh
# .env
JERP_SMTP_HOST=smtp.example.com
JERP_SMTP_PORT=587                 # default: 587 (starttls), 465 (tls), 25 (none)
JERP_SMTP_USER=billing@example.com
JERP_SMTP_PASSWORD=app-password
JERP_SMTP_FROM=Acme Ltd <billing@example.com>
JERP_SMTP_TLS=starttls             # starttls, tls, or none (a relay in your own network only)
```

Then `docker compose --profile https up -d` again. A wrong `JERP_SMTP_TLS` or `JERP_SMTP_FROM` stops the server at start with a message saying what to fix.

- **The document** is attached as a page (`Invoice INV-2026-0042.html`), the same as the printout. The recipient opens it in any browser and can print it or save it as PDF.
- **Subject and text** come from templates (**Company settings → E-mail**), one per kind of document, with placeholders such as `{number}`, `{total}`, `{due_date}`, `{customer}`, `{contact}` and `{company}`; the sender can change both before sending. A signature, a copy to the sender and an address for answers are settings too.
- **Every e-mail goes through a queue** (table `mail_queue`). If the mail server does not answer, it is tried again after 1 minute, 5, 30, 2 and 6 hours, then marked failed. **Server console → E-mail** lists the queue with its state and errors, sends a failed e-mail again, deletes one, and sends a test e-mail.
- **On the record**: sending notes it on the document, and for customers adds a done *E-mail* activity, so the customer's history shows it.
- Only people allowed to work with the document send it (sales for quotes and orders, finance for invoices and reminders, purchasing for purchase orders). The desktop app and the browser-only edition do not send e-mail: print the document and attach it in your e-mail program.

---

## ⏰ Daily jobs

**Company settings → Daily jobs** switches each job on (all are off at first) and sets the time they run (`06:00` by default, in the server's time zone `JERP_TIMEZONE`). If the server was not running then, the jobs run as soon as it starts later the same day.

| Job | What it does |
|---|---|
| Bill contracts | Invoices the contracts that are due (drafts, like the button) |
| Depreciation (first day of the month) | On the first day of a month, books depreciation for the month before |
| Payment reminder proposals | Lists the overdue invoices due for a reminder; finance sees them as notifications. Nothing goes to customers by itself |
| Anonymize old candidates | Anonymizes rejected candidates after the retention period of the settings |
| Material planning (MRP) | Proposes purchases and production for what is short |
| Plan preventive maintenance | Plans the maintenance due in the next 14 days |
| Daily notification e-mails | Sends everybody who chose it a daily e-mail of what waits for them (needs [E-mail](#-e-mail)) |
| Recurring journal entries and deferred revenue | Posts the recurring journal entries that are due (and the reversal of accruals) and releases deferred revenue of the months that have started (Company settings → Finance) |

The changes are made by the user `system` and are in the audit log under that name. **Server console → Daily jobs** shows the last run of each job with its result, and **Run now** starts one by hand. A job that fails is also a server event.

---

## 🔌 Connecting other systems

Other programs (a web shop, a BI tool, a script) use **API tokens** and **webhooks**. Both are managed in **Server console** by administrators.

### API tokens

**Server console → API tokens → New token**: a name (what uses it), the user it acts as, and whether it may only read. The token (`jerp_…`) is shown **once**; the server keeps only its fingerprint. A token sees and does exactly what its user may (the user's role), its use is shown (*last used*), and **Revoke** stops it at once. Read-only tokens cannot change anything; no token can manage the server, set passwords or replace the company data. Create a separate user (for example `shop`, role Sales) for each system, so the audit log names it.

Read records (what the user may see; hidden fields stay hidden):

```sh
TOKEN=jerp_0123...   # from the Server console
curl -H "Authorization: Bearer $TOKEN" "https://jerp.example.com/api/v1/Customer?limit=100&offset=0"
curl -H "Authorization: Bearer $TOKEN" https://jerp.example.com/api/v1/invoice/42
```

The list answers `{"kind": "Customer", "total": 812, "offset": 0, "records": [...]}`; kinds are named like `Customer`, `customer`, `SalesOrder` or `sales_order`. `POST /api/load` with the token returns everything the user may see, like the web app.

Change data with the same commands as the web app (`POST /api/execute`). A command on an existing record needs the revision your copy is from (`x-jerp-rev` of the read), and money or stock commands need a request id (any unique text: sending the same id again never books twice):

```sh
# The revision of your copy: the x-jerp-rev header of a read
REV=$(curl -s -o /dev/null -D - -X POST -H "Authorization: Bearer $TOKEN" -H "content-type: application/json" \
      -d '{}' https://jerp.example.com/api/load | tr -d '\r' | awk 'tolower($1) == "x-jerp-rev:" {print $2}')
# The command is JSON text inside the request ("req")
CMD='{"user":"","now":"","cmd":{"type":"Save","kind":"Lead","record":{"first_name":"Ada","company":"Example Ltd"}}}'
jq -n --arg req "$CMD" --arg rev "$REV" --arg id "$(uuidgen)" '{req: $req, rev: $rev, request_id: $id}' |
  curl -X POST -H "Authorization: Bearer $TOKEN" -H "content-type: application/json" --data-binary @- \
       https://jerp.example.com/api/execute
```

The same in Python, which is easier to read:

```python
import json, urllib.request, uuid
BASE, TOKEN = "https://jerp.example.com/api/", "jerp_0123..."

def call(cmd, **args):
    req = urllib.request.Request(BASE + cmd, json.dumps(args).encode(), method="POST",
                                 headers={"authorization": f"Bearer {TOKEN}", "content-type": "application/json"})
    with urllib.request.urlopen(req) as r:
        return int(r.headers["x-jerp-rev"]), json.loads(r.read() or "null")

rev, data = call("load")
command = {"type": "Save", "kind": "Lead", "record": {"first_name": "Ada", "company": "Example Ltd"}}
call("execute", rev=str(rev), request_id=str(uuid.uuid4()),
     req=json.dumps({"user": "", "now": "", "cmd": command}))
```

A refused command answers `4xx` with the reason as text: `403` (not allowed, or a read-only token), `409` (someone changed the record since your copy: read again), `422`/`400` (the data is not valid).

### Webhooks

**Server console → Webhooks → Add webhook**: the address of the receiving program (`https://`; plain `http://` only to a host in your own network), the events it wants and a secret (left empty, the server makes one and shows it once). Events are named after records and steps: `invoice.posted`, `order.confirmed`, `order.delivered`, `payment.received`, `customer.created`, `customer.updated`, `lead.converted`, `employee.hired`, `leave.approved`, `document.emailed` … ; `invoice.*` takes all events of invoices and `*` everything.

After each saved change the server sends `POST` with a JSON body:

```json
{"event": "invoice.posted", "at": "2026-12-21T10:15:02", "by": "emma", "company": "Acme Ltd",
 "kind": "Invoice", "id": 42, "message": "Invoice INV-2026-0042 posted", "record": { "...": "the record as stored" }}
```

with the headers `X-JERP-Event`, `X-JERP-Delivery` (a number, the same on every try of one call) and `X-JERP-Signature: sha256=<hex>`, the HMAC-SHA256 of the body with the secret. Check it before trusting the call:

```python
import hashlib, hmac

def genuine(body: bytes, header: str, secret: str) -> bool:
    expected = "sha256=" + hmac.new(secret.encode(), body, hashlib.sha256).hexdigest()
    return hmac.compare_digest(expected, header)
```

Answer with any `2xx`. Anything else (or no answer within 10 seconds) is tried again after 1 minute, 5, 30, 2 and 6 hours; redirects are not followed. **Server console → Webhooks** shows the latest deliveries with their state, and **Test** sends a `ping` event. The body holds the whole record, including fields some roles may not see: send it only to systems you trust.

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
| `jerp_lock_wait_seconds{lock=...}` | histogram | Time a request waited to get the data: `write` (a change waits until nobody else has it), `read` (waits for the changes ahead of it) |
| `jerp_lock_wait_p95_seconds{lock=...}`, `jerp_lock_wait_max_seconds{lock=...}` | gauge | 95th percentile of the latest 1000 waits, and the longest wait since the start |
| `jerp_lock_held_seconds{lock="write"}` | histogram | Time a change held the data (run, check and save it); everybody else waits meanwhile. Also `jerp_lock_held_p95_seconds` and `jerp_lock_held_max_seconds` |
| `jerp_replayed_requests_total` | counter | Commands sent again (same request id) and answered from the first result |
| `jerp_sign_ins_total` | counter | Successful sign-ins |
| `jerp_failed_sign_ins_total` | counter | Sign-ins with a wrong username or password |
| `jerp_maintenance_total` | counter | Times the server paused because the database could not confirm a save |
| `jerp_integrity_findings{severity=...}` | gauge | Findings of the last data integrity check (every 30 minutes): `critical`, `warning`, `info` |
| `jerp_last_backup_age_seconds` | gauge | Age of the newest backup in the backup folder (database dump or JERP backup) |

`jerp_integrity_findings` appears after the first check (about 5 minutes after the start; later checks are skipped while nothing has changed), and `jerp_last_backup_age_seconds` once the backup folder holds a backup. Alert on a missing `jerp_last_backup_age_seconds` too.

**Recommended alerts:**

| Alert | Condition | Act |
|---|---|---|
| Server down | `jerp_up == 0` or `jerp_database_reachable == 0` for 2 minutes | See [How it behaves when something fails](#-how-it-behaves-when-something-fails) |
| Data integrity | `jerp_integrity_findings{severity="critical"} > 0` | Open **Administration → Data integrity** in the app, and have the findings fixed the same day |
| No recent backup | `jerp_last_backup_age_seconds > 26 * 3600` | `docker compose logs backup`; check disk space |
| Failing requests | `rate(jerp_commands_total{result="failed"}[5m]) > 0` | `docker compose logs app` |
| Password guessing | `increase(jerp_failed_sign_ins_total[10m]) > 20` | Check the log for the user names involved |
| Slow server | 95th percentile of `jerp_command_duration_seconds` above 2 s for 10 minutes | See [Sizing and performance](#-sizing-and-performance) |

### Server console

You don't need these commands for everyday checks. **Administration → Server console** in the app shows the same information to administrators:

<img src="screenshots/server-console.png" alt="Server console with health, activity, users and backups" width="100%"/>

- health, version, mode, uptime, records and the age of the last backup;
- signed-in users, each with a **Sign out** button;
- counts of commands, conflicts, refusals and failures since the start, the response time (95th percentile) and failed sign-ins;
- the last integrity check;
- the backups, with **Create backup now**, **Verify**, **Download** and **Restore** (database dumps are listed with their check result; restore them by hand, see [Restoring a backup](#restoring-a-backup));
- recent server events (the last 200, also written to the log);
- the e-mail queue, the daily jobs, API tokens, webhooks, two-factor sign-in, single sign-on and SCIM tokens (see the sections above);
- the server's settings, read-only (never passwords, tokens or the database address).

It refreshes every 10 seconds. The console is available on a company server only, to administrators. The [user guide](guide/administration.md#server-console) describes each part.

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

**The database goes away.** If saving fails, the change is taken back and the person sees an error; nothing unsaved is ever shown. If the server cannot tell whether a change was saved, it pauses: it stops serving data, `/health/ready` reports `503`, `jerp_up` becomes 0 and people see *"JERP is paused because the company database cannot be reached ..."*. Every 3 seconds it tries to read the database again and **continues by itself** as soon as it can (log and Server console event: `The data was read back from the database; serving data again`). Nobody needs to restart anything. At start-up the server waits up to about a minute for the database. A database that stops answering (for example a network cut) counts as gone after 20 seconds instead of leaving people waiting. If a backup was being restored at that moment, everybody signs in again once the data is back.

**A second server on the same database.** Only one JERP server may use a company database at a time (it holds a PostgreSQL advisory lock). A second one refuses to start with *"Another JERP server is already using this database."* To move the server, stop the old one first.

**Two people edit the same record.** Every saved change gets a revision number. If someone saves a record that a colleague changed after they opened it, the save is refused (counted as `conflict`) instead of overwriting the colleague's work. The person reopens the record and repeats their change.

**A lost connection.** Every command carries a request id. If the browser sends a command again after a dropped connection, the server returns the first result instead of booking a payment, payroll run or posting twice.

- The server stores a fingerprint of each command with its id, and remembers ids for 30 days. An id sent again with a *different* command is refused (`409`).
- Commands that move money, stock or payroll, and imports and resets, must carry an id; without one they are refused (`428`). The JERP app always sends one.
- Repeated requests are counted in `jerp_replayed_requests_total`.

**Reconnecting after an outage.** When the server reconnects to the database, it compares the database's latest revision with the last one it saved itself. If they differ, for example because a commit's answer was lost or someone wrote to the database directly, the server pauses (maintenance) and reads all data again before it accepts changes. The Server console's **Recent events** shows this as *Maintenance: … reading the data again*. An outdated copy in memory can never overwrite newer data.

**Invalid data is never saved.** Every change is checked as a whole before it is stored:

- dates must exist on the calendar, and an end can't be before its start;
- amounts must be within a sane range;
- links must point to existing records;
- journal entries must balance;
- payments can't exceed what is open;
- returns can't exceed what was sold;
- posted documents can't be changed or deleted, only reversed.

If any check fails, the whole change is refused. A backup being imported is checked the same way.

**A crash or power cut.** Each change is written in one transaction: completely or not at all.

---

## ⚡ Sizing and performance

- **Tested with 50 people working at the same time** on one server (see `load.py` under [Testing a server](#-testing-a-server)).
- **Large companies work:** a company with 10,000 employees, 100,000 invoices and a million stock movements has been tested with 50 people. Saves stay quick; only the first sign-in takes several seconds; see [Measured: a large company](#measured-a-large-company).
- **The first sign-in on a screen downloads the whole company once** (what that role may see). After that only the changes are sent, so the first sign-in of the day takes longest and everything after is quick.
- **Replies are gzip-compressed**, so the data and the web app travel at a fraction of their size.
- Changes are saved one at a time (so nobody writes over half of someone else's change), while reading runs side by side.
- **Large backups** can be imported up to `JERP_MAX_REQUEST_MB` (default 256 MB).

### Measured: a large company

`scripts/test.sh bench` (see [TESTING.md](TESTING.md)) restores the demo
company grown to **10,000 employees, 100,000 invoices, 1,000,000 stock
movements and 200,000 audit entries**, restarts the server and lets **50
people** work for 60 seconds. Last run: 18 December 2026, on GitHub's
computer (the Check workflow's *Benchmark*): 4 CPUs, 16 GB memory, server
capped at 8 GB, PostgreSQL 17 in the next container.

| Measured | Result |
|---|---|
| Backup size (JSON) | 252 MB (needs `JERP_MAX_REQUEST_MB` above 256) |
| Import of that backup | 20 s |
| Database size | 390 MB |
| Start-up (restart until `/health/ready`) | 9 s |
| Server memory: demo data / after restart / at the end | 4 MB / 2.1 GB / 2.3 GB |
| One save with nobody else working | 3 ms (a check for news: 1 ms) |
| Time a change holds the data (mean / p95 / max) | 3 / 5 / 97 ms |
| Wait for the data, changes (mean / p95 / max) | under 1 / under 1 / 29 ms |
| Wait for the data, reads (mean / p95 / max) | under 1 / under 1 / 62 ms |
| Check for news (`rev`), 50 people: median / p95 / max | 1 / 1 / 50 ms (limit 500 ms) |
| Save, 50 people: median / p95 / max | 3 / 4 / 65 ms (limit 2 s) |
| Refresh (changes since), 50 people: median / p95 / max | 1 / 2 / 63 ms (limit 2 s) |
| Sign-in (downloads the company), 50 people: median / p95 / max | 4.4 / 7.6 / 7.7 s (limit 15 s) |
| Throughput | 82 requests per second, about 10 saves per second |

**What this shows.** At this size working in JERP stays quick for 50 people:
checks for news, saves and refreshes answer in milliseconds. The slow part is
the **first sign-in**: the server builds each person's copy of the company
(what their role may see, about 250 MB as JSON here), compresses it and
sends it. One sign-in alone takes about 4 s; 50 within 10 seconds take
about 4 to 8 s each, because the server builds at most one copy per
processor at a time and compresses them apart from the requests of people
who are working. Sign-ins therefore do not slow anyone down (the longest
wait for the data was 62 ms), and after the first one only changes are
sent. Memory (about 2 GB at rest and under load) and start-up (9 s) are fine for one
server. The audit history stays in PostgreSQL; only the newest 5,000
entries are kept in memory, so it costs neither memory nor start-up time.

For a company this large, more processors shorten the morning sign-ins.
`jerp_lock_held_seconds` and `jerp_lock_wait_seconds` in `/metrics` show
whether changes start to wait for each other.
- Keep enough free disk space for the database, `JERP_BACKUP_DAYS` days of database dumps and `JERP_BACKUP_EXPORT_KEEP` JERP backups, plus the manual and *Before restore* backups you keep.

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
| Everybody was signed out | Normal after a restored/imported backup, or after a restart that took longer than `JERP_SESSION_MINUTES` |
| E-mails stay *failed* with an error from the mail server | Check `JERP_SMTP_*` (port and `JERP_SMTP_TLS` belong together: 587 with `starttls`, 465 with `tls`), then **Send again** in **Server console → E-mail** |
| *"E-mail is not set up on this server"* | Set `JERP_SMTP_HOST` and `JERP_SMTP_FROM` and run `docker compose --profile https up -d` again |
| Someone lost the phone with their authenticator app | They sign in with a recovery code, or an administrator resets it in **Server console → Two-factor sign-in** |
| Import of a large backup fails | Raise `JERP_MAX_REQUEST_MB` and restart `app`. If behind your own proxy, raise its upload limit too |
| *"This file was made by a newer version of JERP"* | Update the server first, then import |
| *"The backup folder ... is not writable for the server"* | Run `sudo chown 10001 backups` next to `docker-compose.yml` (the `backup` service normally does this) and restart `app` |
| *"Nothing was restored ..."* | The backup failed verification, or the safety backup could not be written (disk full?). Nothing changed. Read the message, check free space, and try another backup |
| No new files in `./backups` | `docker compose logs backup` (database dumps) and the Server console's **Recent events** (JERP backups). Check `JERP_BACKUP_AT`, `JERP_BACKUP_EXPORT_AT`, `JERP_TIMEZONE` and free disk space |
| `/metrics` answers 401 | Send `Authorization: Bearer <JERP_METRICS_TOKEN>` |
| The single sign-on button sends people back with an error | **Server console → Single sign-on** shows the last error in full and **Test the provider**. Common causes: the redirect URI registered at the provider differs from `JERP_OIDC_REDIRECT_URL` (it must match exactly), the clocks of the two servers differ, or the address is not in `JERP_OIDC_DOMAINS` |
| *"There is no JERP account with the e-mail address …"* | Give the person's account that address in **Users & roles**, or switch on `JERP_OIDC_CREATE_USERS` |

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
| `JERP_IMAGE` | The released image instead of building: `ghcr.io/jmazyar/jerp-server:latest` | `jerp-server` (built locally) |
| `JERP_LOG` | `json` for JSON log lines, `text` otherwise | `text` |
| `JERP_METRICS_TOKEN` | If set, `/metrics` needs `Authorization: Bearer <token>` | open |
| `JERP_MAX_REQUEST_MB` | Largest request in MB, e.g. a backup being imported | `256` |
| `JERP_MAX_FILE_MB` | Largest uploaded document in MB (a CV, a scanned bill) | `10` |
| `JERP_MAX_UPLOAD_MB` | All documents of one upload together in MB, e.g. a job application with its certificates. At least `JERP_MAX_FILE_MB` | `25` |
| `JERP_BACKUP_EXPORT_AT` | Time of the server's daily JERP backup (`.json.gz`), in `JERP_TIMEZONE`. Empty or `off`: none | `02:30` |
| `JERP_BACKUP_EXPORT_KEEP` | How many automatic JERP backups to keep (manual and safety backups such as *Before restore* are kept) | `14` |
| `JERP_SMTP_HOST` | The mail server for outgoing e-mail. Empty: no e-mail | |
| `JERP_SMTP_PORT` | Its port | `587` (`465` with `tls`, `25` with `none`) |
| `JERP_SMTP_USER`, `JERP_SMTP_PASSWORD` | Sign-in at the mail server (empty: none) | |
| `JERP_SMTP_FROM` | Sender, e.g. `Acme Ltd <billing@example.com>` | `JERP_SMTP_USER` |
| `JERP_SMTP_TLS` | `starttls`, `tls` (implicit, port 465) or `none` (a relay in your own network only) | `starttls` |
| `JERP_PUBLIC_URL` | The address people open JERP at, for links in e-mails | `https://<JERP_DOMAIN>` |
| `JERP_OIDC_ISSUER`, `JERP_OIDC_CLIENT_ID` | [Single sign-on](#single-sign-on-openid-connect): the provider's issuer address and JERP's client id there. Empty: off | |
| `JERP_OIDC_CLIENT_SECRET` | The client secret (empty: a public client, PKCE only) | |
| `JERP_OIDC_REDIRECT_URL` | Where the provider sends people back; must end with `/sso/callback` | `<JERP_PUBLIC_URL>/sso/callback` |
| `JERP_OIDC_NAME` | The button: *Sign in with …* | `single sign-on` |
| `JERP_OIDC_SCOPES` | Scopes asked for (`openid` is always added) | `openid email profile` |
| `JERP_OIDC_DOMAINS` | Only e-mail addresses of these domains, comma-separated | any |
| `JERP_OIDC_GROUPS_CLAIM` | The claim with the person's groups (dots for nested ones, e.g. `realm_access.roles`) | `groups` |
| `JERP_SSO_GROUP_ROLES` | `group=Role` pairs separated by `;`, the strongest first, e.g. `erp-admins=Admin;erp-finance=Accountant` | |
| `JERP_OIDC_CREATE_USERS` | `1`: make an account on the first sign-in | `0` |
| `JERP_OIDC_DEFAULT_ROLE` | The role of new accounts whose groups map to none (empty: refuse them) | |
| `JERP_OIDC_TRUST_MFA` | `1`: every single sign-on counts as two-factor | `0` |
| `JERP_OIDC_PASSWORD_SIGN_IN` | Who may still use a password: `1` everyone, `admins`, `0` nobody | `1` |
| `JERP_SCIM_DEFAULT_ROLE` | [Provisioning](#provisioning-scim): the role of new accounts | `Employee` |
| `JERP_SCIM_MANAGE_ADMINS` | `1`: provisioning may change administrators and make new ones | `0` |

Set inside the container by `docker-compose.yml` and the image; change them only if you run the server without the compose file:

| Setting | Meaning | Default |
|---|---|---|
| `DATABASE_URL` | PostgreSQL connection, e.g. `postgres://jerp:secret@db:5432/jerp` | required |
| `JERP_LISTEN` | Address and port the server listens on | `0.0.0.0:8080` |
| `JERP_WEB_DIR` | Folder with the built web app | `/app/web` in the image |
| `JERP_BACKUP_DIR` | Folder for JERP backups (also lists the database dumps), mounted from `./backups`. Must be writable for user id 10001 | `/app/backups` |

**Everyday commands:**

```sh
docker compose ps                         # what is running, healthy or not
docker compose logs -f app                # follow the server log
docker compose restart app                # restart JERP (people stay signed in)
docker compose down                       # stop; data and backups are kept
docker compose down -v --rmi all          # remove everything, INCLUDING THE DATA
```

---

## 🧪 Testing a server

> To test the whole system after a change, before a release, or as part of building it, use `scripts/test.sh` (see [TESTING.md](TESTING.md)). It runs every test below in Docker. This section explains how to run the server tests by hand.

The repository has test scripts in `server/tests/` that run against a live server. They need a **test server** started with `JERP_MODE=development` and `JERP_START=demo` on an empty database, and they change its data: never point them at your real company.

Start a separate test stack next to (not instead of) your real one:

```sh
printf 'POSTGRES_PASSWORD=local-test-db\nJERP_MODE=development\nJERP_START=demo\nJERP_PORT=8081\n' > test.env
docker compose -p jerp-test --env-file test.env up -d --build --wait db app
```

| Script | What it checks | Run |
|---|---|---|
| `multi_user.py` | Several people at once: sign-in, permissions, conflicting edits refused, repeated requests, colleagues' changes, the Server console's backups and integrity check, API tokens, webhooks, two-factor sign-in, e-mail without a mail server, the daily jobs and record history | `python3 server/tests/multi_user.py http://localhost:8081` |
| `browser.py` | The real web app in Chromium: sign-in, two people editing one record, period closing, Server console, data integrity, idle sign-out, no crashes | in the Playwright image, see below |
| `upgrade.py` | A database written by an older server still works after updating | `before` on the old server, then `after` on the new one |
| `load.py` | Many simultaneous users, optionally with a large company | `python3 server/tests/load.py http://localhost:8081 --users 50 --seconds 60` |

`multi_user.py`, `upgrade.py` and `load.py` need only Python 3 (standard library). Run them from the repository folder.

**More `multi_user.py` checks** are switched on with shell commands in environment variables: `RESTART_CMD` (restart the server), `DB_STOP_CMD` and `DB_START_CMD` (database outage and recovery), `SECOND_SERVER_CMD` (a second server must refuse to start), `PSQL_CMD` (runs `psql` on the company database: another writer while the server's connection is lost), and `IDLE_SECONDS` (the server's `JERP_SESSION_MINUTES` in seconds, to test idle sign-out).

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
