#!/bin/sh
# Nightly backup of the JERP database (runs in the "backup" service).
# Writes /backups/jerp-YYYY-MM-DD_HHMM.dump (pg_dump custom format) at $AT
# every day, plus one at start-up, and deletes backups older than $KEEP_DAYS.
# Each dump is checked with `pg_restore --list`: <name>.ok when it can be
# read (the server console shows it as verified), <name>.bad when not.
# Restore: see "Backups" in the README.
set -eu
AT="${AT:-02:30}"
KEEP_DAYS="${KEEP_DAYS:-14}"
# The JERP server (user id 10001) writes its exports into the same folder.
APP_UID="${APP_UID:-10001}"

chown "$APP_UID" /backups 2>/dev/null || echo "$(date -Iseconds) could not make /backups writable for the JERP server (user $APP_UID)" >&2

backup() {
  file="/backups/jerp-$(date +%Y-%m-%d_%H%M).dump"
  if pg_dump --format=custom --file="$file.part"; then
    mv "$file.part" "$file"
    rm -f "$file.ok" "$file.bad"
    if entries=$(pg_restore --list "$file" 2>/dev/null | grep -cv '^;'); then
      echo "pg_restore --list read it: $entries entries, $(du -h "$file" | cut -f1)" > "$file.ok.part"
      mv "$file.ok.part" "$file.ok"
      echo "$(date -Iseconds) backup written and checked: $file ($(du -h "$file" | cut -f1), $entries entries)"
    else
      echo "pg_restore --list could not read it" > "$file.bad"
      echo "$(date -Iseconds) BACKUP CHECK FAILED: $file cannot be read by pg_restore" >&2
    fi
  else
    rm -f "$file.part"
    echo "$(date -Iseconds) BACKUP FAILED" >&2
  fi
  find /backups -name 'jerp-*.dump' -mtime +"$KEEP_DAYS" -delete
  # Markers whose dump is gone.
  for marker in /backups/jerp-*.dump.ok /backups/jerp-*.dump.bad; do
    [ -e "$marker" ] && [ ! -e "${marker%.*}" ] && rm -f "$marker"
  done
  return 0
}

backup
while true; do
  now=$(date +%s)
  next=$(date -d "today $AT" +%s)
  [ "$next" -le "$now" ] && next=$(date -d "tomorrow $AT" +%s)
  sleep $((next - now))
  backup
done
