#!/usr/bin/env bash
# Import matrix-built artifacts without compiling in the publishing job.
set -euo pipefail

: "${SEWA_PREBUILT_DIR:?Set SEWA_PREBUILT_DIR to the downloaded build artifacts}"
target=""
next_is_target=0
for arg in "$@"; do
  if [[ "$next_is_target" -eq 1 ]]; then
    target="$arg"
    next_is_target=0
    continue
  fi
  case "$arg" in
    --target=*) target="${arg#--target=}" ;;
    --target) next_is_target=1 ;;
  esac
done

case "$target" in
  x86_64-unknown-linux-gnu|aarch64-unknown-linux-gnu) ;;
  *) echo "Unsupported or missing release target: $target" >&2; exit 1 ;;
esac

source_binary="$SEWA_PREBUILT_DIR/$target/sewa-controller"
if [[ ! -f "$source_binary" || ! -x "$source_binary" ]]; then
  echo "Missing executable release artifact: $source_binary" >&2
  exit 1
fi

agents_dir="$SEWA_PREBUILT_DIR/agents"
agent_targets=(
  x86_64-unknown-linux-musl
  aarch64-unknown-linux-musl
  x86_64-apple-darwin
  aarch64-apple-darwin
)
for agent_target in "${agent_targets[@]}"; do
  agent_binary="$agents_dir/sewa-agent-$agent_target"
  if [[ ! -f "$agent_binary" || ! -x "$agent_binary" ]]; then
    echo "Missing executable agent artifact: $agent_binary" >&2
    exit 1
  fi
done

mkdir -p "target/$target/release" "target/sewa-agent"
cp "$source_binary" "target/$target/release/sewa-controller"
for agent_target in "${agent_targets[@]}"; do
  cp "$agents_dir/sewa-agent-$agent_target" "target/sewa-agent/sewa-agent-$agent_target"
done
