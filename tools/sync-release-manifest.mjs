#!/usr/bin/env node
// Regenerates releases/<version>/manifest.json and the per-platform
// SHA256SUMS.txt files from freshly built release assets.
//
// The release workflow uses this so the checksums recorded in the repository
// always describe the artifacts that were actually uploaded, instead of being
// copied over by hand.
//
// Usage:
//   node tools/sync-release-manifest.mjs --version 0.1.6 --assets-dir build
//   node tools/sync-release-manifest.mjs --version 0.1.6 --plan plan.json
//
// In --assets-dir mode the asset names are parsed as
// InputMesh-v<version>-<platform>-<arch>.<extension>. In --plan mode the plan
// file lists the assets explicitly:
//
//   {
//     "macos": {
//       "architecture": "arm64",
//       "assets": [
//         { "name": "InputMesh-v0.1.6-macos-arm64.dmg", "path": "build/x.dmg" }
//       ]
//     },
//     "windows": { "architecture": "x64", "assets": [ ... ] }
//   }

import { createHash } from "node:crypto";
import { existsSync, mkdirSync, readFileSync, readdirSync, writeFileSync } from "node:fs";
import { resolve } from "node:path";

function parseArguments(argv) {
  const parsed = {};
  for (let index = 0; index < argv.length; index += 1) {
    const argument = argv[index];
    if (!argument.startsWith("--")) continue;
    const name = argument.slice(2);
    const value = argv[index + 1];
    if (value === undefined || value.startsWith("--")) {
      throw new Error("missing value for --" + name);
    }
    parsed[name] = value;
    index += 1;
  }
  return parsed;
}

function sha256(path) {
  const hash = createHash("sha256");
  hash.update(readFileSync(path));
  return hash.digest("hex");
}

function formatSums(assets) {
  return assets.map((asset) => asset.sha256 + "  " + asset.name).join("\n") + "\n";
}

/// Derives the platform and architecture of an asset from its file name.
function describeAsset(name) {
  // The installer of Windows carries an extra word, for example
  // "InputMesh-v0.1.7-windows-x64-setup.exe". The architecture ends before
  // that word, so the name allows any number of extra parts.
  const match = /^InputMesh-v(?<version>[0-9][^-]*)-(?<platform>[a-z]+)-(?<arch>[a-z0-9]+)(?<suffix>(?:-[a-z0-9]+)*)\.(?<extension>[a-z0-9.]+)$/.exec(name);
  if (!match?.groups) {
    throw new Error("unrecognised release asset name: " + name);
  }
  return { platform: match.groups.platform, architecture: match.groups.arch };
}

/// Builds the plan from the files that were downloaded or built.
function planFromDirectory(directory, version) {
  const entries = readdirSync(directory).filter((name) => name.startsWith("InputMesh-v"));
  const platforms = {};
  for (const name of entries) {
    const { platform, architecture } = describeAsset(name);
    platforms[platform] ??= { architecture, assets: [] };
    platforms[platform].assets.push({ name, path: resolve(directory, name) });
  }
  if (Object.keys(platforms).length === 0) {
    throw new Error("no release assets found in " + directory);
  }
  return platforms;
}

const arguments_ = parseArguments(process.argv.slice(2));
const version = arguments_.version;
if (!version) {
  console.error("usage: sync-release-manifest.mjs --version <version> [--assets-dir <dir> | --plan <file>]");
  process.exit(2);
}

const root = resolve(import.meta.dirname, "..");
let plan;
if (arguments_.plan) {
  plan = JSON.parse(readFileSync(resolve(root, arguments_.plan), "utf8"));
} else if (arguments_["assets-dir"]) {
  plan = planFromDirectory(resolve(root, arguments_["assets-dir"]), version);
} else {
  console.error("either --assets-dir or --plan is required");
  process.exit(2);
}

const releaseDirectory = resolve(root, "releases/v" + version);
const manifestPath = resolve(releaseDirectory, "manifest.json");
const previous = existsSync(manifestPath)
  ? JSON.parse(readFileSync(manifestPath, "utf8"))
  : { schemaVersion: 1, status: "draft", version, tag: "v" + version, platforms: {} };

const platforms = {};
for (const [platform, description] of Object.entries(plan)) {
  const assets = description.assets.map((asset) => {
    const path = resolve(root, asset.path);
    if (!existsSync(path)) {
      throw new Error("missing release asset: " + asset.path);
    }
    return { name: asset.name, sha256: sha256(path) };
  });
  assets.sort((left, right) => left.name.localeCompare(right.name));

  const sumsDirectory = resolve(releaseDirectory, platform);
  mkdirSync(sumsDirectory, { recursive: true });
  writeFileSync(resolve(sumsDirectory, "SHA256SUMS.txt"), formatSums(assets));

  const previousPlatform = previous.platforms?.[platform] ?? {};
  platforms[platform] = {
    architecture: description.architecture ?? previousPlatform.architecture ?? null,
    sourceDirectories: previousPlatform.sourceDirectories ?? [],
    assets,
  };
}

const manifest = {
  ...previous,
  schemaVersion: 1,
  version,
  tag: "v" + version,
  status: "verified",
  platforms,
};

mkdirSync(releaseDirectory, { recursive: true });
writeFileSync(manifestPath, JSON.stringify(manifest, null, 2) + "\n");

console.log("release v" + version + ": wrote " + Object.keys(platforms).length + " platform manifests");
