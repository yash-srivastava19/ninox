#!/usr/bin/env bash
# Runs the job with fake gates, fake git and a fake profile switch. Nothing real is built or changed.
set -u
job=$(realpath power-profile-check)
run() { # name slow_factor drift fail_at unplug_at
  T=$(mktemp -d "$PWD/sandbox.XXXXXX"); R=$T/home/Desktop/Programming/2026_Q4_Projects/ruru
  mkdir -p "$T/bin" "$T/power/AC" "$T/cpu/cpu0/cpufreq" "$R/compiler/src"
  echo 1 > "$T/power/AC/online"; echo 2000000 > "$T/cpu/cpu0/cpufreq/scaling_cur_freq"; echo "0.2 0 0" > "$T/load"; echo balanced > "$T/profile"; echo 0 > "$T/n"; touch "$R/compiler/src/main.rs"
  printf '#!/bin/sh\n[ "$1" = get ] && cat "%s/profile" || echo "$2" > "%s/profile"\n' "$T" "$T" > "$T/bin/powerprofilesctl"
  printf '#!/bin/sh\nif [ "$4" = add ]; then cp -r "$2" "$7"; else rm -rf "$6"; fi\n' > "$T/bin/git"
  cat > "$R/x" <<X
#!/bin/sh
n=\$((\$(cat $T/n) + 1)); echo \$n > $T/n; echo "\$n \$1 base=\$RURU_BASE" >> $T/calls
[ \$n = $5 ] && echo 0 > $T/power/AC/online
s=0.04; [ "\$(cat $T/profile)" = power-saver ] && s=$2; [ \$n -gt 16 ] && s=$3
sleep \$s; [ \$n != $4 ]
X
  chmod +x "$T/bin/"* "$R/x"
  HOME=$T/home PATH=$T/bin:$PATH POWER_DIR=$T/power CPU_DIR=$T/cpu LOADAVG=$T/load SAMPLE_STEP=0.02 QUIET_STEP=0.02 QUIET_TRIES=2 "$job" > "$T/out" 2>&1; code=$?
  O=$(ls -d "$T"/home/.cache/ruru/nightly/*/power-profile)
  echo "$1: exit $code | $(grep -hE 'verdict|stopped' "$T/out" | tail -1) | calls $(wc -l < "$T/calls") | rows $(($(wc -l < "$O/times.tsv" 2>/dev/null || echo 1) - 1)) | gate logs $(ls "$O" | grep -cE '^[1-4]-.*\.log$') | profile back: $(cat "$T/profile") | tree left: $([ -e "$T/home/.cache/ruru/power-profile-tree" ] && echo YES || echo no)"
  [ "$1" = slow ] && { cat "$T/out"; pgrep -f "$T" >/dev/null && echo "LEFTOVER PROCESS"; }
  rm -rf "$T"
}
run slow 0.4 0.04 0 0
run same 0.04 0.04 0 0
run drift 0.4 0.4 0 0
run gate-fails 0.1 0.04 10 0
run unplugged 0.1 0.04 0 7
run warmup-fails 0.1 0.04 2 0
