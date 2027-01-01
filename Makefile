.PHONY: check lint test perf fmt

check: lint test   ## the gate: everything but the timings

lint:
	cargo fmt --all --check
	cargo clippy --workspace --all-targets --quiet -- -D warnings

test:
	cargo test --quiet --workspace

fmt:
	cargo fmt --all

# the timings of every scene: only on a quiet machine
perf:
	@scripts/perf.sh
