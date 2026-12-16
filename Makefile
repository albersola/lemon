-include .env

HOST ?= 127.0.0.1
PORT ?= 3456
GIT_COMMON_DIR := $(shell git rev-parse --git-common-dir 2>/dev/null)
CARGO_TARGET_DIR ?= $(if $(GIT_COMMON_DIR),$(shell cd "$(GIT_COMMON_DIR)/.." && pwd)/target,target)
CARGO_PROFILE ?= release-fast
export HOST PORT CARGO_TARGET_DIR

FRONTEND_DIST := frontend/dist/index.html
FRONTEND_SRC := $(shell find frontend/src frontend/public -type f 2>/dev/null) \
	frontend/index.html frontend/package.json frontend/pnpm-lock.yaml \
	frontend/tsconfig.json frontend/tsconfig.app.json frontend/tsconfig.node.json \
	frontend/vite.config.ts

.PHONY: build frontend backend run install dev-backend dev-frontend clean

build: frontend backend

frontend/node_modules: frontend/package.json frontend/pnpm-lock.yaml
	cd frontend && pnpm install --frozen-lockfile
	@touch $@

$(FRONTEND_DIST): frontend/node_modules $(FRONTEND_SRC)
	cd frontend && pnpm run build
	@touch $@

frontend: $(FRONTEND_DIST)

backend: frontend
	cargo build --profile $(CARGO_PROFILE)

run: $(FRONTEND_DIST)
	cargo build
	$(CARGO_TARGET_DIR)/debug/lemon

install: build
	./scripts/install.sh --bin $(CARGO_TARGET_DIR)/$(CARGO_PROFILE)/lemon

dev-backend:
	cargo run

dev-frontend: frontend/node_modules
	cd frontend && pnpm run dev -- --host $(HOST)

clean:
	cargo clean
	rm -rf frontend/dist
