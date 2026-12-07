#!/usr/bin/env python3
"""Bundle the OwnCommit IDE extension into a VS Code-compatible .vsix archive.

Uses only the Python 3 standard library (`zipfile`, `xml.sax.saxutils`, etc.)
so packaging works offline and cross-platform with zero external dependencies.
"""

from __future__ import annotations

import argparse
import json
import os
import platform
import stat
import sys
import time
import zipfile
from pathlib import Path
from xml.sax.saxutils import escape, quoteattr


RUST_TARGET_MAP: dict[str, tuple[str, str]] = {
    "x86_64-unknown-linux-gnu": ("linux", "x64"),
    "x86_64-unknown-linux-musl": ("linux", "x64"),
    "aarch64-unknown-linux-gnu": ("linux", "arm64"),
    "aarch64-unknown-linux-musl": ("linux", "arm64"),
    "armv7-unknown-linux-gnueabihf": ("linux", "armhf"),
    "x86_64-apple-darwin": ("darwin", "x64"),
    "aarch64-apple-darwin": ("darwin", "arm64"),
    "x86_64-pc-windows-msvc": ("win32", "x64"),
    "x86_64-pc-windows-gnu": ("win32", "x64"),
    "aarch64-pc-windows-msvc": ("win32", "arm64"),
    "i686-pc-windows-msvc": ("win32", "ia32"),
}

PLATFORM_ALIASES: dict[str, str] = {
    "linux": "linux",
    "darwin": "darwin",
    "macos": "darwin",
    "osx": "darwin",
    "win32": "win32",
    "windows": "win32",
}

ARCH_ALIASES: dict[str, str] = {
    "x64": "x64",
    "x86_64": "x64",
    "amd64": "x64",
    "arm64": "arm64",
    "aarch64": "arm64",
    "ia32": "ia32",
    "x86": "ia32",
    "i386": "ia32",
    "i686": "ia32",
    "armhf": "armhf",
    "armv7l": "armhf",
}

CONTENT_TYPE_BY_EXT: dict[str, str] = {
    "cjs": "application/javascript",
    "css": "text/css",
    "d.ts": "text/plain",
    "exe": "application/octet-stream",
    "html": "text/html",
    "ico": "image/x-icon",
    "js": "application/javascript",
    "json": "application/json",
    "map": "application/json",
    "md": "text/markdown",
    "mjs": "application/javascript",
    "png": "image/png",
    "svg": "image/svg+xml",
    "toml": "text/plain",
    "ts": "text/plain",
    "txt": "text/plain",
    "vsixmanifest": "text/xml",
    "xml": "text/xml",
    "yaml": "text/plain",
    "yml": "text/plain",
}

EXTENSIONLESS_TEXT_NAMES = {"license", "readme", "changelog", "notice", "copying"}


def detect_host_platform_arch() -> tuple[str, str]:
    sys_name = platform.system().lower()
    plat = PLATFORM_ALIASES.get(sys_name)
    if not plat:
        raise ValueError(f"Unsupported host OS '{platform.system()}'; pass --platform explicitly.")

    mach = platform.machine().lower()
    arch = ARCH_ALIASES.get(mach)
    if not arch:
        raise ValueError(
            f"Unsupported host architecture '{platform.machine()}'; pass --arch explicitly."
        )
    return plat, arch


def normalize_platform(value: str) -> str:
    norm = PLATFORM_ALIASES.get(value.strip().lower())
    if not norm:
        raise ValueError(
            f"Unsupported platform '{value}'. Expected one of: linux, darwin, win32."
        )
    return norm


def normalize_arch(value: str) -> str:
    norm = ARCH_ALIASES.get(value.strip().lower())
    if not norm:
        raise ValueError(
            f"Unsupported architecture '{value}'. Expected one of: x64, arm64, ia32, armhf."
        )
    return norm


def resolve_target_platform_arch(
    target_triple: str | None,
    plat_arg: str | None,
    arch_arg: str | None,
    binary_path: Path | None,
    universal: bool,
) -> tuple[str, str] | None:
    if universal:
        if binary_path or target_triple or plat_arg or arch_arg:
            raise ValueError("--universal cannot be combined with --binary, --target, --platform, or --arch.")
        return None

    if not binary_path and not target_triple and not plat_arg and not arch_arg:
        return None

    host_plat, host_arch = detect_host_platform_arch()
    plat: str | None = None
    arch: str | None = None

    if target_triple:
        mapped = RUST_TARGET_MAP.get(target_triple.strip())
        if not mapped:
            raise ValueError(
                f"Unknown Rust target triple '{target_triple}'. Pass --platform and --arch directly."
            )
        plat, arch = mapped

    if plat_arg:
        plat = normalize_platform(plat_arg)
    if arch_arg:
        arch = normalize_arch(arch_arg)

    if plat is None:
        if binary_path is not None and binary_path.name.lower().endswith(".exe"):
            plat = "win32"
        else:
            plat = host_plat
    if arch is None:
        arch = host_arch

    return plat, arch


def load_package_manifest(ext_dir: Path) -> dict:
    pkg_path = ext_dir / "package.json"
    if not pkg_path.is_file():
        raise FileNotFoundError(f"Extension manifest not found: {pkg_path}")

    with pkg_path.open("r", encoding="utf-8") as fh:
        pkg = json.load(fh)

    for key in ("name", "version"):
        val = pkg.get(key)
        if not isinstance(val, str) or not val.strip():
            raise ValueError(f"{pkg_path} is missing required non-empty string field '{key}'.")

    return pkg


def validate_compiled_output(ext_dir: Path, pkg: dict) -> Path:
    out_dir = ext_dir / "out"
    if not out_dir.is_dir():
        raise FileNotFoundError(
            f"Compiled extension output directory not found: {out_dir}. "
            "Run 'npm --prefix extensions/vscode run compile' first."
        )

    main_rel = pkg.get("main")
    if isinstance(main_rel, str) and main_rel.strip():
        main_path = (ext_dir / main_rel).resolve()
        if not main_path.is_file():
            raise FileNotFoundError(
                f"Extension entrypoint '{main_rel}' not found at {main_path}. "
                "Run 'npm --prefix extensions/vscode run compile' first."
            )

    return out_dir


def collect_files(
    repo_root: Path,
    ext_dir: Path,
    pkg: dict,
    out_dir: Path,
    binary_path: Path | None,
    target_plat_arch: tuple[str, str] | None,
    include_tests: bool,
) -> tuple[list[tuple[Path, str, int]], bool, bool, str | None]:
    entries: list[tuple[Path, str, int]] = []

    pkg_path = ext_dir / "package.json"
    entries.append((pkg_path, "extension/package.json", 0o644))

    readme_path = ext_dir / "README.md"
    has_readme = readme_path.is_file()
    if not has_readme:
        raise FileNotFoundError(f"Extension README.md not found: {readme_path}")
    entries.append((readme_path, "extension/README.md", 0o644))

    license_path = repo_root / "LICENSE"
    has_license = license_path.is_file()
    if not has_license:
        raise FileNotFoundError(f"Repository LICENSE file not found: {license_path}")
    entries.append((license_path, "extension/LICENSE", 0o644))

    icon_rel: str | None = None
    pkg_icon = pkg.get("icon")
    if isinstance(pkg_icon, str) and pkg_icon.strip():
        candidate = (ext_dir / pkg_icon).resolve()
        if candidate.is_file():
            rel_icon = candidate.relative_to(ext_dir.resolve()).as_posix()
            icon_rel = rel_icon
            entries.append((candidate, f"extension/{rel_icon}", 0o644))

    for file_path in sorted(p for p in out_dir.rglob("*") if p.is_file()):
        rel = file_path.relative_to(out_dir)
        if not include_tests and rel.parts and rel.parts[0] == "test":
            continue
        if file_path.suffix == ".map":
            continue
        if file_path.name == ".DS_Store":
            continue
        entries.append((file_path, f"extension/out/{rel.as_posix()}", 0o644))

    adapters_dir = repo_root / "adapters"
    if not adapters_dir.is_dir():
        raise FileNotFoundError(f"Adapters directory not found: {adapters_dir}")
    for file_path in sorted(p for p in adapters_dir.rglob("*") if p.is_file()):
        if file_path.name == ".DS_Store":
            continue
        rel = file_path.relative_to(adapters_dir)
        entries.append((file_path, f"extension/adapters/{rel.as_posix()}", 0o644))

    if binary_path is not None:
        if not binary_path.is_file():
            raise FileNotFoundError(f"Compiled owncommit binary not found: {binary_path}")
        if target_plat_arch is None:
            raise ValueError("Target platform/arch must be resolved when bundling --binary.")
        plat, arch = target_plat_arch
        bin_name = (
            "owncommit.exe"
            if plat == "win32" or binary_path.name.lower().endswith(".exe")
            else "owncommit"
        )
        entries.append((binary_path, f"extension/bin/{plat}-{arch}/{bin_name}", 0o755))

    return entries, has_readme, has_license, icon_rel


def build_vsix_manifest(
    pkg: dict,
    target_plat_arch: tuple[str, str] | None,
    has_readme: bool,
    has_license: bool,
    icon_rel: str | None,
) -> str:
    ext_id = pkg["name"].strip()
    version = pkg["version"].strip()
    publisher = str(pkg.get("publisher") or "owncommit").strip()
    display_name = str(pkg.get("displayName") or ext_id).strip()
    description = str(pkg.get("description") or "").strip()
    engine = str(pkg.get("engines", {}).get("vscode") or "^1.90.0").strip()

    keywords = [str(k).strip() for k in pkg.get("keywords", []) if str(k).strip()]
    categories = [str(c).strip() for c in pkg.get("categories", []) if str(c).strip()]
    ext_kind_raw = pkg.get("extensionKind")
    if isinstance(ext_kind_raw, list) and ext_kind_raw:
        ext_kind = ",".join(str(x).strip() for x in ext_kind_raw if str(x).strip())
    elif isinstance(ext_kind_raw, str) and ext_kind_raw.strip():
        ext_kind = ext_kind_raw.strip()
    else:
        ext_kind = "ui,workspace"

    identity_attrs = [
        'Language="en-US"',
        f"Id={quoteattr(ext_id)}",
        f"Version={quoteattr(version)}",
        f"Publisher={quoteattr(publisher)}",
    ]
    if target_plat_arch is not None:
        plat, arch = target_plat_arch
        identity_attrs.append(f"TargetPlatform={quoteattr(f'{plat}-{arch}')}")

    metadata_lines = [
        f"    <Identity {' '.join(identity_attrs)} />",
        f"    <DisplayName>{escape(display_name)}</DisplayName>",
        f'    <Description xml:space="preserve">{escape(description)}</Description>',
    ]
    if keywords:
        metadata_lines.append(f"    <Tags>{escape(','.join(keywords))}</Tags>")
    if categories:
        metadata_lines.append(f"    <Categories>{escape(','.join(categories))}</Categories>")
    metadata_lines.append("    <GalleryFlags>Public</GalleryFlags>")
    metadata_lines.extend(
        [
            "    <Properties>",
            f'      <Property Id="Microsoft.VisualStudio.Code.Engine" Value={quoteattr(engine)} />',
            '      <Property Id="Microsoft.VisualStudio.Code.ExtensionDependencies" Value="" />',
            '      <Property Id="Microsoft.VisualStudio.Code.ExtensionPack" Value="" />',
            f'      <Property Id="Microsoft.VisualStudio.Code.ExtensionKind" Value={quoteattr(ext_kind)} />',
            "    </Properties>",
        ]
    )
    if has_license:
        metadata_lines.append("    <License>extension/LICENSE</License>")
    if icon_rel:
        metadata_lines.append(f"    <Icon>extension/{escape(icon_rel)}</Icon>")

    asset_lines = [
        '    <Asset Type="Microsoft.VisualStudio.Code.Manifest" Path="extension/package.json" Addressable="true" />'
    ]
    if has_readme:
        asset_lines.append(
            '    <Asset Type="Microsoft.VisualStudio.Services.Content.Details" Path="extension/README.md" Addressable="true" />'
        )
    if has_license:
        asset_lines.append(
            '    <Asset Type="Microsoft.VisualStudio.Services.Content.License" Path="extension/LICENSE" Addressable="true" />'
        )
    if icon_rel:
        asset_lines.append(
            f'    <Asset Type="Microsoft.VisualStudio.Services.Icons.Default" Path={quoteattr(f"extension/{icon_rel}")} Addressable="true" />'
        )

    lines = [
        '<?xml version="1.0" encoding="utf-8"?>',
        '<PackageManifest Version="2.0.0" xmlns="http://schemas.microsoft.com/developer/vsx-schema/2011" xmlns:d="http://schemas.microsoft.com/developer/vsx-schema-design/2011">',
        "  <Metadata>",
        *metadata_lines,
        "  </Metadata>",
        "  <Installation>",
        '    <InstallationTarget Id="Microsoft.VisualStudio.Code" />',
        "  </Installation>",
        "  <Dependencies />",
        "  <Assets>",
        *asset_lines,
        "  </Assets>",
        "</PackageManifest>",
    ]
    return "\n".join(lines) + "\n"


def build_content_types_xml(arcnames: list[str]) -> str:
    defaults: dict[str, str] = {"vsixmanifest": "text/xml"}
    overrides: dict[str, str] = {}

    for arcname in arcnames:
        if arcname == "[Content_Types].xml":
            continue
        basename = arcname.rsplit("/", 1)[-1]
        if "." in basename and not basename.startswith("."):
            ext = basename.rsplit(".", 1)[-1].lower()
            defaults.setdefault(ext, CONTENT_TYPE_BY_EXT.get(ext, "application/octet-stream"))
        else:
            content_type = (
                "text/plain"
                if basename.lower() in EXTENSIONLESS_TEXT_NAMES
                else "application/octet-stream"
            )
            overrides[f"/{arcname}"] = content_type

    lines = [
        '<?xml version="1.0" encoding="utf-8"?>',
        '<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">',
    ]
    for ext in sorted(defaults):
        lines.append(
            f"  <Default Extension={quoteattr(ext)} ContentType={quoteattr(defaults[ext])} />"
        )
    for part_name in sorted(overrides):
        lines.append(
            f"  <Override PartName={quoteattr(part_name)} ContentType={quoteattr(overrides[part_name])} />"
        )
    lines.append("</Types>")
    return "\n".join(lines) + "\n"


def resolve_zip_datetime(src_path: Path | None) -> tuple[int, int, int, int, int, int]:
    epoch_env = os.environ.get("SOURCE_DATE_EPOCH")
    if epoch_env and epoch_env.isdigit():
        ts = int(epoch_env)
    elif src_path is not None:
        ts = int(src_path.stat().st_mtime)
    else:
        ts = int(time.time())

    tm = time.gmtime(max(ts, 315532800))  # ZIP format minimum year is 1980
    return (tm.tm_year, tm.tm_mon, tm.tm_mday, tm.tm_hour, tm.tm_min, tm.tm_sec)


def write_vsix_archive(
    out_path: Path,
    manifest_xml: str,
    content_types_xml: str,
    files: list[tuple[Path, str, int]],
) -> None:
    out_path.parent.mkdir(parents=True, exist_ok=True)
    tmp_path = out_path.with_suffix(f"{out_path.suffix}.tmp.{os.getpid()}")

    try:
        with zipfile.ZipFile(
            tmp_path, "w", compression=zipfile.ZIP_DEFLATED, compresslevel=9
        ) as zf:
            for meta_name, meta_body in (
                ("[Content_Types].xml", content_types_xml),
                ("extension.vsixmanifest", manifest_xml),
            ):
                zinfo = zipfile.ZipInfo(meta_name, date_time=resolve_zip_datetime(None))
                zinfo.create_system = 3
                zinfo.external_attr = (stat.S_IFREG | 0o644) << 16
                zf.writestr(zinfo, meta_body.encode("utf-8"))

            for src_path, arcname, mode in files:
                zinfo = zipfile.ZipInfo(arcname, date_time=resolve_zip_datetime(src_path))
                zinfo.create_system = 3
                zinfo.external_attr = (stat.S_IFREG | mode) << 16
                zf.writestr(zinfo, src_path.read_bytes())

        os.replace(tmp_path, out_path)
    finally:
        if tmp_path.exists():
            tmp_path.unlink()


def parse_args(argv: list[str]) -> argparse.Namespace:
    default_repo_root = Path(__file__).resolve().parent.parent
    parser = argparse.ArgumentParser(
        description="Package the OwnCommit VS Code/IDE extension into a .vsix archive.",
    )
    parser.add_argument(
        "--binary",
        type=Path,
        default=None,
        help="Path to compiled owncommit binary to bundle at extension/bin/<platform>-<arch>/owncommit[.exe].",
    )
    parser.add_argument(
        "--platform",
        default=None,
        help="Target VS Code platform (linux, darwin, win32). Defaults to --target or host OS.",
    )
    parser.add_argument(
        "--arch",
        default=None,
        help="Target CPU architecture (x64, arm64, ia32, armhf). Defaults to --target or host CPU.",
    )
    parser.add_argument(
        "--target",
        default=None,
        help="Rust target triple (e.g. x86_64-unknown-linux-gnu) used to derive --platform and --arch.",
    )
    parser.add_argument(
        "--universal",
        action="store_true",
        help="Build a platform-independent .vsix without a bundled binary or TargetPlatform.",
    )
    parser.add_argument(
        "--out",
        type=Path,
        default=None,
        help="Explicit output .vsix file path (overrides --out-dir and default filename).",
    )
    parser.add_argument(
        "--out-dir",
        type=Path,
        default=None,
        help="Directory for generated .vsix archive (default: <repo-root>/dist).",
    )
    parser.add_argument(
        "--extension-dir",
        type=Path,
        default=None,
        help="Path to extension directory (default: <repo-root>/extensions/vscode).",
    )
    parser.add_argument(
        "--repo-root",
        type=Path,
        default=default_repo_root,
        help="Repository root directory (default: parent of scripts/).",
    )
    parser.add_argument(
        "--include-tests",
        action="store_true",
        help="Include extensions/vscode/out/test/** files in the VSIX package.",
    )
    return parser.parse_args(argv)


def main(argv: list[str] | None = None) -> int:
    args = parse_args(sys.argv[1:] if argv is None else argv)

    repo_root = args.repo_root.resolve()
    ext_dir = (args.extension_dir or (repo_root / "extensions" / "vscode")).resolve()
    out_dir = (args.out_dir or (repo_root / "dist")).resolve()
    binary_path = args.binary.resolve() if args.binary else None

    try:
        target_plat_arch = resolve_target_platform_arch(
            args.target, args.platform, args.arch, binary_path, args.universal
        )
        pkg = load_package_manifest(ext_dir)
        out_compiled_dir = validate_compiled_output(ext_dir, pkg)
        files, has_readme, has_license, icon_rel = collect_files(
            repo_root=repo_root,
            ext_dir=ext_dir,
            pkg=pkg,
            out_dir=out_compiled_dir,
            binary_path=binary_path,
            target_plat_arch=target_plat_arch,
            include_tests=args.include_tests,
        )
    except (FileNotFoundError, ValueError, json.JSONDecodeError) as exc:
        print(f"error: {exc}", file=sys.stderr)
        return 1

    version = pkg["version"].strip()
    if args.out is not None:
        out_path = args.out.resolve()
    elif target_plat_arch is not None:
        plat, arch = target_plat_arch
        out_path = out_dir / f"owncommit-vscode-{version}-{plat}-{arch}.vsix"
    else:
        out_path = out_dir / f"owncommit-vscode-{version}.vsix"

    manifest_xml = build_vsix_manifest(
        pkg=pkg,
        target_plat_arch=target_plat_arch,
        has_readme=has_readme,
        has_license=has_license,
        icon_rel=icon_rel,
    )
    arcnames = [arcname for _, arcname, _ in files] + ["extension.vsixmanifest"]
    content_types_xml = build_content_types_xml(arcnames)

    write_vsix_archive(
        out_path=out_path,
        manifest_xml=manifest_xml,
        content_types_xml=content_types_xml,
        files=files,
    )

    target_label = f"{target_plat_arch[0]}-{target_plat_arch[1]}" if target_plat_arch else "universal"
    print(f"Packaged VSIX ({target_label}, {len(files) + 2} entries): {out_path}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
