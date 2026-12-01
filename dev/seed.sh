#!/usr/bin/env sh
# Create an events calendar and a task list in the dev Radicale.
set -eu
BASE="${RADICALE_URL:-http://127.0.0.1:5232}"
AUTH="${RADICALE_AUTH:-dev:dev}"
USER="${AUTH%%:*}"

mkcal() { # id name color component
  curl -fsS -u "$AUTH" -X MKCALENDAR "$BASE/$USER/$1/" \
    -H 'Content-Type: application/xml; charset=utf-8' --data-binary @- <<XML
<?xml version="1.0" encoding="utf-8"?>
<c:mkcalendar xmlns:d="DAV:" xmlns:c="urn:ietf:params:xml:ns:caldav" xmlns:i="http://apple.com/ns/ical/">
  <d:set><d:prop>
    <d:displayname>$2</d:displayname>
    <i:calendar-color>$3</i:calendar-color>
    <c:supported-calendar-component-set><c:comp name="$4"/></c:supported-calendar-component-set>
  </d:prop></d:set>
</c:mkcalendar>
XML
  echo "created $1 ($2)"
}

# Touch the principal first so Radicale creates the user's collection.
curl -fsS -u "$AUTH" -X PROPFIND -H 'Depth: 0' "$BASE/$USER/" >/dev/null
mkcal personal "Personal" "#3b82f6" VEVENT
mkcal work "Work" "#e5484d" VEVENT
mkcal tasks "Tasks" "#22c55e" VTODO
