import type { ClientConfigResponse } from "../api/types";
import type { DesktopOs } from "./format";

function escapePsSingle(val: string): string {
  return val.replace(/'/g, "''");
}

function escapeShSingle(val: string): string {
  return val.replace(/'/g, `'\\''`);
}

export function buildProvisioningScript(
  platform: DesktopOs,
  config: ClientConfigResponse,
  opts: { autoInstall: boolean; permanentPassword: string },
): { filename: string; title: string; content: string } {
  const cfg = config.config_string;
  const pw = opts.permanentPassword;

  if (platform === "windows") {
    const lines = [
      "# RustDeck Silent Fleet Provisioning Script (Windows PowerShell Admin)",
      "$ErrorActionPreference = 'Stop'",
      `$ConfigStr = '${escapePsSingle(cfg)}'`,
      "$Exe = Join-Path $env:ProgramFiles 'RustDesk\\rustdesk.exe'",
    ];
    if (opts.autoInstall) {
      lines.push(
        "if (-not (Test-Path $Exe)) {",
        "  Write-Host 'Installing RustDesk via winget...'",
        "  winget install --id RustDesk.RustDesk --silent --accept-package-agreements --accept-source-agreements",
        "}",
      );
    }
    lines.push(
      "if (-not (Test-Path $Exe)) { throw 'RustDesk executable not found at Program Files\\RustDesk\\rustdesk.exe' }",
      "& $Exe --config $ConfigStr",
    );
    if (pw === "<REDACTED>") {
      lines.push("& $Exe --password '<REDACTED>'");
    } else if (pw) {
      // PowerShell treats typographic quotes as delimiters, so keep password bytes out of its syntax.
      const bytes = new TextEncoder().encode(pw);
      const encoded = btoa(Array.from(bytes, (byte) => String.fromCharCode(byte)).join(""));
      lines.push(`& $Exe --password ([System.Text.Encoding]::UTF8.GetString([System.Convert]::FromBase64String('${encoded}')))`);
    }
    lines.push(
      "Restart-Service -Name 'RustDesk' -ErrorAction SilentlyContinue",
      "Write-Host 'RustDesk provisioned for RustDeck.'",
    );
    return {
      filename: "rustdeck-provision-windows.ps1",
      title: "PowerShell Provisioning Script (.ps1)",
      content: lines.join("\n"),
    };
  }

  if (platform === "macos") {
    const lines = [
      "#!/usr/bin/env bash",
      "# RustDeck Silent Fleet Provisioning Script (macOS)",
      "set -euo pipefail",
      `CONFIG_STR='${escapeShSingle(cfg)}'`,
      'APP_BIN="/Applications/RustDesk.app/Contents/MacOS/RustDesk"',
    ];
    if (opts.autoInstall) {
      lines.push(
        'if [ ! -x "$APP_BIN" ]; then',
        '  echo "Installing RustDesk via Homebrew Cask..."',
        "  brew install --cask rustdesk",
        "fi",
      );
    }
    lines.push('"$APP_BIN" --config "$CONFIG_STR"');
    if (pw) {
      lines.push(`sudo "$APP_BIN" --password '${escapeShSingle(pw)}'`);
    }
    lines.push('echo "RustDesk provisioned for RustDeck."');
    return {
      filename: "rustdeck-provision-macos.sh",
      title: "macOS Provisioning Script (.sh)",
      content: lines.join("\n"),
    };
  }

  const lines = [
    "#!/usr/bin/env bash",
    "# RustDeck Silent Fleet Provisioning Script (Linux)",
    "set -euo pipefail",
    `CONFIG_STR='${escapeShSingle(cfg)}'`,
  ];
  if (opts.autoInstall) {
    lines.push(
      "if ! command -v rustdesk >/dev/null 2>&1; then",
      '  echo "RustDesk not found, fetching latest release package..."',
      '  ARCH="$(uname -m)"',
      '  case "$ARCH" in x86_64) RARCH="x86_64" ;; aarch64|arm64) RARCH="aarch64" ;; *) echo "Unsupported arch: $ARCH"; exit 1 ;; esac',
      '  umask 077',
      '  TMP_DIR="$(mktemp -d)"',
      "  trap 'rm -rf \"$TMP_DIR\"' EXIT",
      "  if command -v apt-get >/dev/null 2>&1; then",
      '    FORMAT=deb',
      "  elif command -v dnf >/dev/null 2>&1; then",
      '    FORMAT=rpm',
      "  else",
      '    echo "Install RustDesk manually for this distribution." >&2; exit 1',
      "  fi",
      '  fetch() { curl --proto "=https" --proto-redir "=https" -fsSL --retry 2 --max-time 300 -o "$1" "$2"; }',
      '  fetch "$TMP_DIR/release.json" https://api.github.com/repos/rustdesk/rustdesk/releases/latest',
      '  SHA256="-"',
      '  URL=""',
      "  if command -v python3 >/dev/null 2>&1; then",
      '    python3 - "$TMP_DIR/release.json" "$RARCH" "$FORMAT" >"$TMP_DIR/asset" <<\'PY\'',
      "import json, re, sys",
      "path, arch, fmt = sys.argv[1:]",
      'with open(path, encoding="utf-8") as f:',
      "    release = json.load(f)",
      'tag = release["tag_name"]',
      'if not re.fullmatch(r"[0-9]+(?:\\.[0-9]+)+", tag):',
      '    sys.exit("Unexpected RustDesk release tag")',
      'name = f"rustdesk-{tag}-{arch}.deb" if fmt == "deb" else f"rustdesk-{tag}-0.{arch}.rpm"',
      'asset = next((a for a in release.get("assets", []) if a.get("name") == name), {})',
      'digest = asset.get("digest") or ""',
      'sha = digest[7:] if re.fullmatch(r"sha256:[0-9a-fA-F]{64}", digest) else "-"',
      'url = asset.get("browser_download_url") or f"https://github.com/rustdesk/rustdesk/releases/download/{tag}/{name}"',
      'if not url.startswith("https://github.com/rustdesk/rustdesk/releases/download/"):',
      '    sys.exit("Unexpected RustDesk download URL")',
      'print(sha, url)',
      "PY",
      '    read -r SHA256 URL <"$TMP_DIR/asset"',
      "  else",
      "    TAG=\"$(sed -n 's/.*\"tag_name\"[[:space:]]*:[[:space:]]*\"\\([0-9][0-9.]*\\)\".*/\\1/p' \"$TMP_DIR/release.json\" | head -n1)\"",
      "    if ! printf '%s' \"$TAG\" | grep -Eq '^[0-9]+(\\.[0-9]+)+$'; then",
      '      echo "Unexpected RustDesk release tag" >&2; exit 1',
      "    fi",
      '    if [ "$FORMAT" = deb ]; then',
      '      PKG_NAME="rustdesk-${TAG}-${RARCH}.deb"',
      "    else",
      '      PKG_NAME="rustdesk-${TAG}-0.${RARCH}.rpm"',
      "    fi",
      '    URL="https://github.com/rustdesk/rustdesk/releases/download/${TAG}/${PKG_NAME}"',
      "  fi",
      '  PKG="$TMP_DIR/rustdesk.$FORMAT"',
      '  fetch "$PKG" "$URL"',
      '  if [ "$SHA256" != "-" ] && command -v sha256sum >/dev/null 2>&1; then',
      '    printf "%s  %s\\n" "$SHA256" "$PKG" | sha256sum --check --strict -',
      '  elif [ "${RUSTDESK_REQUIRE_SHA256:-0}" = "1" ]; then',
      '    echo "SHA-256 verification required (RUSTDESK_REQUIRE_SHA256=1) but digest or sha256sum is unavailable." >&2; exit 1',
      "  else",
      '    echo "Warning: SHA-256 digest unavailable; continuing with HTTPS-verified GitHub release." >&2',
      "  fi",
      '  if [ "$FORMAT" = deb ]; then',
      "    sudo apt-get update -qq",
      '    sudo apt-get install -y "$PKG"',
      "  else",
      '    sudo dnf install -y "$PKG"',
      "  fi",
      "fi",
    );
  }
  lines.push('rustdesk --config "$CONFIG_STR"');
  if (pw) {
    lines.push(`sudo rustdesk --password '${escapeShSingle(pw)}'`);
  }
  lines.push(
    "sudo systemctl restart rustdesk 2>/dev/null || true",
    'echo "RustDesk provisioned for RustDeck."',
  );
  return {
    filename: "rustdeck-provision-linux.sh",
    title: "Linux Provisioning Script (.sh)",
    content: lines.join("\n"),
  };
}
