import { readFileSync } from "node:fs";
import { resolve } from "node:path";

const root = process.cwd();
const packageJson = JSON.parse(readFileSync(resolve(root, "package.json"), "utf8"));
const cargoLock = readFileSync(resolve(root, "src-tauri/Cargo.lock"), "utf8");

function minorVersion(versionRange, label) {
  const match = String(versionRange ?? "").match(/(\d+)\.(\d+)\.\d+/);
  if (!match) {
    throw new Error(`Cannot determine ${label} version from "${versionRange}".`);
  }
  return `${match[1]}.${match[2]}`;
}

const tauriPackage = cargoLock
  .split(/(?=^\[\[package\]\]$)/m)
  .find((block) => /^name = "tauri"$/m.test(block));

const rustVersion = tauriPackage?.match(/^version = "([^"]+)"$/m)?.[1];
if (!rustVersion) {
  throw new Error('Could not find the locked Rust package "tauri" in src-tauri/Cargo.lock.');
}

const rustMinor = minorVersion(rustVersion, "Rust tauri");
const apiMinor = minorVersion(packageJson.dependencies?.["@tauri-apps/api"], "@tauri-apps/api");
const cliMinor = minorVersion(packageJson.devDependencies?.["@tauri-apps/cli"], "@tauri-apps/cli");

if (apiMinor !== rustMinor || cliMinor !== rustMinor) {
  throw new Error(
    [
      "Tauri package version mismatch.",
      `Rust tauri: ${rustVersion} (minor ${rustMinor})`,
      `@tauri-apps/api: ${packageJson.dependencies["@tauri-apps/api"]} (minor ${apiMinor})`,
      `@tauri-apps/cli: ${packageJson.devDependencies["@tauri-apps/cli"]} (minor ${cliMinor})`,
      "Keep the JavaScript API and CLI on the same major/minor as the locked Rust tauri crate."
    ].join("\n")
  );
}

console.log(`Tauri versions aligned: Rust ${rustVersion}, JS API ${apiMinor}.x, CLI ${cliMinor}.x`);
