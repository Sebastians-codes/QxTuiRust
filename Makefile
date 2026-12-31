.PHONY: check lint test parity oracle perf fmt

check: lint test parity   ## the gate: everything but the timings

lint:
	cargo fmt --all --check
	cargo clippy --workspace --all-targets --quiet -- -D warnings

test:
	cargo test --quiet --workspace --exclude parity

# the C# original, answering scripts (built again only when it or its scripts changed)
oracle:
	@scripts/oracle.sh

parity: oracle
	cargo test --quiet -p parity

fmt:
	cargo fmt --all

# the timings, C# (native) against the port: only on a quiet machine
perf:
	@scripts/perf.sh
