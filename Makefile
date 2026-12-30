# Builds pi-dashboard on Linux, macOS and Windows (from an MSYS2 UCRT64 shell).
NAME    := pi-dashboard
VERSION := $(shell sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -n 1)
CARGO   ?= cargo
PREFIX  ?= $(HOME)/.local
ARGS    ?=

ifeq ($(OS),Windows_NT)
  PLATFORM := windows
  EXE      := .exe
  CONFIG   ?= $(shell cygpath -u "$(LOCALAPPDATA)")/$(NAME)
else ifeq ($(shell uname -s),Darwin)
  PLATFORM := macos
  CONFIG   ?= $(HOME)/.config/$(NAME)
else
  PLATFORM := linux
  CONFIG   ?= $(or $(XDG_CONFIG_HOME),$(HOME)/.config)/$(NAME)
endif

BIN     := target/release/$(NAME)$(EXE)
ARCHIVE := $(NAME)-$(VERSION)-$(PLATFORM)-$(shell uname -m)

.DEFAULT_GOAL := build
.PHONY: help deps build run test install uninstall package clean

help: ## Show this list
	@echo "$(NAME) $(VERSION) on $(PLATFORM)"
	@sed -n 's/^\([a-z]*\):.*## \(.*\)/\1|\2/p' Makefile | \
	  while IFS='|' read -r t d; do printf '  make %-10s %s\n' "$$t" "$$d"; done

deps: ## Install build requirements (apt, Homebrew or MSYS2)
ifeq ($(PLATFORM),linux)
	@command -v apt-get >/dev/null || { echo "No apt here. Install Rust 1.85+, pkg-config, and the GTK 4, libsoup 3 and WebKitGTK 6.0 development packages."; exit 1; }
	sudo apt-get install -y rustc cargo pkg-config libgtk-4-dev libsoup-3.0-dev libwebkitgtk-6.0-dev swayidle wlopm \
	  libgstreamer1.0-dev gstreamer1.0-gtk4 gstreamer1.0-plugins-base gstreamer1.0-plugins-good gstreamer1.0-libav
else ifeq ($(PLATFORM),macos)
	brew install rust pkgconf gtk4 libsoup glib-networking
else
	pacman -S --needed --noconfirm $(addprefix mingw-w64-ucrt-x86_64-,rust pkgconf gtk4 libsoup3 glib-networking)
endif

build: ## Build the release binary (default)
	$(CARGO) build --release --locked

run: build ## Build and start; pass options with ARGS=--fullscreen
	./$(BIN) $(ARGS)

test: ## Run the tests
	$(CARGO) test --release --locked

install: build ## Install to PREFIX (default ~/.local); keeps an existing config
	mkdir -p "$(DESTDIR)$(PREFIX)/bin" "$(DESTDIR)$(CONFIG)"
	install -m 755 $(BIN) "$(DESTDIR)$(PREFIX)/bin/"
	test -e "$(DESTDIR)$(CONFIG)/dashboard.toml" || install -m 644 dashboard.toml "$(DESTDIR)$(CONFIG)/"
ifeq ($(PLATFORM),linux)
	mkdir -p "$(DESTDIR)$(PREFIX)/share/applications"
	sed 's|^Exec=[^ ]*|Exec="$(PREFIX)/bin/$(NAME)"|' $(NAME).desktop > "$(DESTDIR)$(PREFIX)/share/applications/$(NAME).desktop"
endif

uninstall: ## Remove what install added, except the config
	rm -f "$(DESTDIR)$(PREFIX)/bin/$(NAME)$(EXE)" "$(DESTDIR)$(PREFIX)/share/applications/$(NAME).desktop"

package: build ## Make dist/<name>-<version>-<platform>-<cpu>.tar.gz
	rm -rf "dist/$(ARCHIVE)"
	mkdir -p "dist/$(ARCHIVE)"
	cp $(BIN) dashboard.toml README.md CHANGELOG.md "dist/$(ARCHIVE)/"
	tar -C dist -czf "dist/$(ARCHIVE).tar.gz" "$(ARCHIVE)"
	rm -rf "dist/$(ARCHIVE)"
	@echo "Created dist/$(ARCHIVE).tar.gz"

clean: ## Delete build output
	$(CARGO) clean
	rm -rf dist
