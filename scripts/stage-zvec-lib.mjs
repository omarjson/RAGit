// Stage the zvec shared library so the bundled app can load it at runtime.
//
// The Rust build downloads it into target/<profile>/build/zvec-rust-sys-*/out,
// and nothing copies it into the installer. Run from `beforeBundleCommand`
// (after the build, when the library exists) and copy it to src-tauri/binaries/,
// where the bundle configs pick it up:
//   Linux:   /usr/lib/libzvec_c_api.so   ($ORIGIN/../lib of /usr/bin/ragit)
//   Windows: beside the executable
//   macOS:   Contents/lib/libzvec_c_api.dylib ($ORIGIN/../lib of MacOS/ragit)
import { copyFileSync, mkdirSync, readdirSync } from "node:fs";
import { basename, dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const root = dirname(dirname(fileURLToPath(import.meta.url)));
const profile = process.env.TAURI_ENV_DEBUG ? "debug" : "release";
const libraryNames =
  process.platform === "win32"
    ? ["zvec_c_api.dll"]
    : process.platform === "darwin"
      ? ["libzvec_c_api.dylib"]
      : ["libzvec_c_api.so"];

/** Depth-first search for the shared library under `dir`. */
function findLibrary(dir, depth = 0) {
  if (depth > 8) {
    return null;
  }
  let entries;
  try {
    entries = readdirSync(dir, { withFileTypes: true });
  } catch {
    return null;
  }
  for (const entry of entries) {
    if (entry.isFile() && libraryNames.includes(entry.name)) {
      return join(dir, entry.name);
    }
  }
  for (const entry of entries) {
    if (entry.isDirectory()) {
      const found = findLibrary(join(dir, entry.name), depth + 1);
      if (found) {
        return found;
      }
    }
  }
  return null;
}

const target = join(root, "src-tauri", "target");
const searchRoots = [
  join(target, profile, "build"),
  target,
];

let found = null;
for (const searchRoot of searchRoots) {
  found = findLibrary(searchRoot);
  if (found) {
    break;
  }
}

if (!found) {
  console.error(
    `zvec: could not find ${libraryNames.join(" or ")} under ${target}. ` +
      "The installed app would fail to start, so bundling is aborted.",
  );
  process.exit(1);
}

const outDir = join(root, "src-tauri", "binaries");
mkdirSync(outDir, { recursive: true });
const destination = join(outDir, basename(found));
copyFileSync(found, destination);
console.log(`zvec: staged ${basename(found)} for the ${profile} bundle`);
