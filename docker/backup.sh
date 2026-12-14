#!/bin/sh
# Nightly backup of the JERP database (runs in the "backup" service).
# Writes /backups/jerp-YYYY-MM-DD_HHMM.dump (pg_dump custom format) at $AT
# every day, plus one at start-up, and deletes backups older than $KEEP_DAYS.
# Restore: see "Backups" in the README.
set -eu
AT="${AT:-02:30}"
KEEP_DAYS="${KEEP_DAYS:-14}"

backup() {
  file="/backups/jerp-$(date +%Y-%m-%d_%H%M).dump"
  if pg_dump --format=custom --file="$file.part"; then
    mv "$file.part" "$file"
    echo "$(date -Iseconds) backup written: $file ($(du -h "$file" | cut -f1))"
  else
    rm -f "$file.part"
    echo "$(date -Iseconds) BACKUP FAILED" >&2
  fi
  find /backups -name 'jerp-*.dump' -mtime +"$KEEP_DAYS" -delete
}

backup
while true; do
  now=$(date +%s)
  next=$(date -d "today $AT" +%s)
  [ "$next" -le "$now" ] && next=$(date -d "tomorrow $AT" +%s)
  sleep $((next - now))
  backup
done
