#!/usr/bin/env bash
set -euo pipefail

BIN="${1:-target/release/poni}"
if [[ ! -x "$BIN" ]]; then
    echo "error: backend binary not executable: $BIN" >&2
    exit 1
fi

TMP_HOME="$(mktemp -d /tmp/cutie-dbus-test.XXXXXX)"
cleanup() {
    rm -rf "$TMP_HOME"
}
trap cleanup EXIT

exec dbus-run-session -- env PONI_HOME="$TMP_HOME" bash -euo pipefail -s "$BIN" << 'EOF'
BIN="$1"
"$BIN" &
PID=$!

stop_backend() {
    if kill -0 "$PID" 2>/dev/null; then
        kill -TERM "$PID" 2>/dev/null || true
        wait "$PID" 2>/dev/null || true
    fi
}
trap stop_backend EXIT

# Wait up to 3 seconds for bus name ownership.
for _ in $(seq 1 30); do
    if busctl --user list | grep -q "com.oyenza.Cutie "; then
        break
    fi
    sleep 0.1
done

echo "[1/8] GetProtocolVersion"
ver="$(busctl --user call com.oyenza.Cutie /com/oyenza/Cutie com.oyenza.Cutie1 GetProtocolVersion)"
echo "  $ver"
[[ "$ver" == "uu 1 0" ]]

echo "[2/8] GetSnapshot"
snap="$(busctl --user call com.oyenza.Cutie /com/oyenza/Cutie com.oyenza.Cutie1 GetSnapshot)"
echo "$snap" | grep -q '"clock_text"'
echo "$snap" | grep -q '"status" s "ready"'

echo "[3/8] GetCapabilities"
caps="$(busctl --user call com.oyenza.Cutie /com/oyenza/Cutie com.oyenza.Cutie1 GetCapabilities)"
echo "  $caps"
echo "$caps" | grep -q '"clock" true'

echo "[4/8] ExecuteCommand ping"
ping_res="$(busctl --user call com.oyenza.Cutie /com/oyenza/Cutie com.oyenza.Cutie1 ExecuteCommand 'sa{sv}' ping 0)"
echo "  $ping_res"
[[ "$ping_res" == 'bss true "" "pong"' ]]

echo "[5/8] ExecuteCommand rejects invalid command"
bad_res="$(busctl --user call com.oyenza.Cutie /com/oyenza/Cutie com.oyenza.Cutie1 ExecuteCommand 'sa{sv}' 'rm -rf /' 0)"
echo "  $bad_res"
echo "$bad_res" | grep -q 'false "invalid_command"'

echo "[6/8] ExecuteCommand rejects unknown command"
unk_res="$(busctl --user call com.oyenza.Cutie /com/oyenza/Cutie com.oyenza.Cutie1 ExecuteCommand 'sa{sv}' no_such_cmd 0)"
echo "  $unk_res"
echo "$unk_res" | grep -q 'false "unknown_command"'

echo "[7/8] SetUiState validates and updates properties"
ok_exp="$(busctl --user call com.oyenza.Cutie /com/oyenza/Cutie com.oyenza.Cutie1 SetUiState sv expanded b true)"
[[ "$ok_exp" == 'bss true "" ""' ]]
exp_prop="$(busctl --user get-property com.oyenza.Cutie /com/oyenza/Cutie com.oyenza.Cutie1 IsExpanded)"
echo "  IsExpanded: $exp_prop"
[[ "$exp_prop" == "b true" ]]

bad_page="$(busctl --user call com.oyenza.Cutie /com/oyenza/Cutie com.oyenza.Cutie1 SetUiState sv active_page s nonexistent)"
echo "  bad page: $bad_page"
echo "$bad_page" | grep -q 'false "invalid_args"'

ok_page="$(busctl --user call com.oyenza.Cutie /com/oyenza/Cutie com.oyenza.Cutie1 SetUiState sv active_page s focus)"
[[ "$ok_page" == 'bss true "" ""' ]]
page_prop="$(busctl --user get-property com.oyenza.Cutie /com/oyenza/Cutie com.oyenza.Cutie1 ActivePage)"
echo "  ActivePage: $page_prop"
[[ "$page_prop" == 's "focus"' ]]

echo "[8/8] ExecuteCommand quit shuts down cleanly"
quit_res="$(busctl --user call com.oyenza.Cutie /com/oyenza/Cutie com.oyenza.Cutie1 ExecuteCommand 'sa{sv}' quit 0)"
[[ "$quit_res" == 'bss true "" "stopping"' ]]
wait "$PID"
RC=$?
echo "  exit code: $RC"
[[ "$RC" -eq 0 ]]

echo "All Phase 2 D-Bus integration checks passed."
EOF
