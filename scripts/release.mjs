#!/usr/bin/env node
// Local release-bump script for cube-nirs.
//
//   npm run release -- X.Y.Z
//
// Bumps the version in package.json, src-tauri/Cargo.toml,
// src-tauri/tauri.conf.json and the cube-nirs block of src-tauri/Cargo.lock,
// then commits "Bump version to X.Y.Z" and creates an annotated tag vX.Y.Z.
// It does not push: pushing the tag starts .github/workflows/release.yml.

import { execFileSync } from "node:child_process";
import { readFileSync, writeFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { dirname, join } from "node:path";

const repoRoot = join(dirname(fileURLToPath(import.meta.url)), "..");

function die(msg) {
  console.error(`\x1b[31merror:\x1b[0m ${msg}`);
  process.exit(1);
}

function git(...args) {
  return execFileSync("git", args, { cwd: repoRoot, encoding: "utf8" }).trim();
}

const version = process.argv[2];
if (!version) {
  console.log("usage: npm run release -- X.Y.Z");
  process.exit(0);
}
if (!/^\d+\.\d+\.\d+$/.test(version)) {
  die(`"${version}" is not a valid semver (expected X.Y.Z, digits only)`);
}
const tag = `v${version}`;

if (git("status", "--porcelain")) {
  die("working tree is not clean — commit or stash your changes first");
}
if (git("tag", "--list", tag)) {
  die(`tag ${tag} already exists`);
}

const edits = [
  { file: "package.json", re: /("version"\s*:\s*")\d+\.\d+\.\d+(")/ },
  { file: "src-tauri/Cargo.toml", re: /(^version\s*=\s*")\d+\.\d+\.\d+(")/m },
  { file: "src-tauri/tauri.conf.json", re: /("version"\s*:\s*")\d+\.\d+\.\d+(")/ },
  { file: "src-tauri/Cargo.lock", re: /(name = "cube-nirs"\r?\nversion = ")\d+\.\d+\.\d+(")/ },
];

const touched = [];
for (const { file, re } of edits) {
  const path = join(repoRoot, file);
  const before = readFileSync(path, "utf8");
  if (!re.test(before)) die(`could not find a version to bump in ${file}`);
  const after = before.replace(re, `$1${version}$2`);
  if (after === before) die(`version in ${file} is already ${version}`);
  writeFileSync(path, after);
  touched.push(file);
  console.log(`  bumped ${file}`);
}

git("add", ...touched);
git("commit", "-m", `Bump version to ${version}`);
git("tag", "-a", tag, "-m", `Release ${tag}`);

console.log(`\n\x1b[32m✓\x1b[0m committed and tagged ${tag}\n`);
console.log("next steps:");
console.log("  git push origin HEAD");
console.log(`  git push origin ${tag}     # builds the NSIS installer into a draft GitHub release`);
console.log("  then publish the draft release on GitHub");
