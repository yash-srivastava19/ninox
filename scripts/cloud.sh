#!/bin/sh
# Sets up ninox in a cloud session: ./scripts/cloud.sh [project repositories' folder]
# Safe to run again. It needs root, and the project's repositories next to this one.
set -eu

ninox=$(cd "$(dirname "$0")/.." && pwd)
repos=${1:-$(dirname "$ninox")}
shared=${NINOX_SHARED:-/mnt/project-files/ninox/ledger}
tla=$HOME/.local/share/tla/tla2tools.jar
tla_copy=${NINOX_TLA_COPY:-/mnt/project-files/ninox/tools/tla2tools.jar}
tla_sha256=660e7b331afbf57249801377f8352d12d953c838bf94e1dedd6b4c42bc6766c8
missing=0

for repo in ruru ruru-docs ruru-bench ruru-verify; do
    if [ ! -d "$repos/$repo/.git" ]; then
        echo "MISSING $repos/$repo: clone it there first"
        missing=1
    elif [ "$(git -C "$repos/$repo" rev-parse --is-shallow-repository)" = true ]; then
        git -C "$repos/$repo" fetch -q --unshallow origin
    fi
done
[ "$missing" = 0 ] || exit 1

if ! ls /usr/lib/llvm-*/lib/clang/*/lib/linux/libclang_rt.asan-* >/dev/null 2>&1; then
    version=$(clang --version | sed -n 's/.*version \([0-9]*\).*/\1/p' | head -1)
    apt-get update -qq
    apt-get install -y -qq "libclang-rt-$version-dev" >/dev/null
fi

is_pinned() {
    echo "$tla_sha256  $1" | sha256sum --check --status 2>/dev/null
}

if ! is_pinned "$tla"; then
    mkdir -p "$(dirname "$tla")"
    if is_pinned "$tla_copy"; then
        cp "$tla_copy" "$tla.part"
    else
        curl -fsSL -o "$tla.part" https://github.com/tlaplus/tlaplus/releases/download/v1.8.0/tla2tools.jar
    fi
    if ! is_pinned "$tla.part"; then
        rm -f "$tla.part"
        echo "tla2tools.jar is not the pinned build: v1.8.0 is rebuilt upstream, so check the new one and update tla_sha256 in $0"
        exit 1
    fi
    mv "$tla.part" "$tla"
fi

cargo build -q --release --manifest-path "$ninox/Cargo.toml"

cat >/usr/local/bin/ninox <<EOF
#!/bin/sh
# Written by ninox scripts/cloud.sh.
# Root can read any file, which breaks tests about permissions, so that power is dropped.
# In a worktree, ship and checkpoint act on that worktree.
case "\${2:-}" in
ship | checkpoint)
    if [ -z "\${NINOX_PATH:-}" ] && top=\$(git rev-parse --show-toplevel 2>/dev/null) && [ -f "\$top/.git" ]; then
        export NINOX_PATH="\$top"
    fi
    ;;
esac
if [ -z "\${NINOX_LEDGER:-}" ] && [ -d "$(dirname "$(dirname "$shared")")" ]; then
    export NINOX_LEDGER="$shared/\${CLAUDE_CODE_SESSION_ID:-unknown}.jsonl"
fi
exec setpriv --bounding-set -dac_override,-dac_read_search --inh-caps -dac_override,-dac_read_search \\
    "$ninox/target/release/ninox" "\$@"
EOF
chmod 755 /usr/local/bin/ninox

echo "ninox $(git -C "$ninox" rev-parse --short HEAD) is ready: run \`ninox ruru pr\`"
