import { spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
import {
  chmodSync,
  copyFileSync,
  existsSync,
  mkdirSync,
  mkdtempSync,
  readFileSync,
  rmSync,
  writeFileSync,
} from "node:fs";
import { tmpdir } from "node:os";
import { basename, dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

// Held at 26.7.28. From 26.9.9 Xray-core refuses VLESS without TLS or
// encryption, and Trojan without TLS, to a public server address, so those
// share links stop working. Moving up needs the app to reject them first, and
// later versions also refuse the `vnext` and `servers` settings it writes.
export const XRAY_VERSION = "v26.7.28";
export const XRAY_SOURCE_URL = `https://github.com/XTLS/Xray-core/tree/${XRAY_VERSION}`;
export const XRAY_LICENSE_FILE = "xray-LICENSE.txt";

export const XRAY_ASSETS = {
  "aarch64-apple-darwin": {
    name: "Xray-macos-arm64-v8a.zip",
    sha256: "9b99a351febe31b7e0c7f22deeb1577a1da0b98aaa51aec7fd17832e68cf63d6",
  },
  "x86_64-unknown-linux-gnu": {
    name: "Xray-linux-64.zip",
    sha256: "8195d909f1109b8f3d99eefe401a3c451d7bf4af71f24d3815420f77e5dd2a40",
  },
  "aarch64-unknown-linux-gnu": {
    name: "Xray-linux-arm64-v8a.zip",
    sha256: "f5698bb218ada3b4022db26fafc39601c5f53b46b19eb76c9616325985807501",
  },
  "x86_64-pc-windows-msvc": {
    name: "Xray-windows-64.zip",
    sha256: "c7172078fca4711bcd92a4774dcd1822544579c58816197575c47533317fd8d1",
  },
  "aarch64-pc-windows-msvc": {
    name: "Xray-windows-arm64-v8a.zip",
    sha256: "2d61646f79fdc6724e68a41eb235f6a7253cfac2809caa736ad065f6c10e14a2",
  },
};

const MANIFEST_DIR = dirname(fileURLToPath(import.meta.url));

export function requestedTarget() {
  const targetIndex = process.argv.indexOf("--target");
  if (targetIndex !== -1 && process.argv[targetIndex + 1]) {
    return process.argv[targetIndex + 1];
  }
  if (process.env.TARGET) {
    return process.env.TARGET;
  }

  const result = spawnSync("rustc", ["-vV"], { encoding: "utf8" });
  const match = result.stdout?.match(/^host:\s*(.+)$/m);
  if (!match) {
    throw new Error("Unable to determine the Rust target");
  }
  return match[1].trim();
}

function sha256(bytes) {
  return createHash("sha256").update(bytes).digest("hex");
}

function sha256File(path) {
  return sha256(readFileSync(path));
}

export function xrayBinaryName(target) {
  return `xray-${target}${target.includes("windows") ? ".exe" : ""}`;
}

export function xrayDownloadUrl(assetName) {
  return `https://github.com/XTLS/Xray-core/releases/download/${XRAY_VERSION}/${assetName}`;
}

// `powershell -Command "<script>" a b` appends the trailing values to the
// command text rather than binding them to $args, so the script ran with a
// null -LiteralPath. Handing the paths over as environment variables binds
// them for real and sidesteps quoting of Windows paths and spaces.
//
// A PowerShell 7 parent (the default shell on Windows runners) hands its own
// module folders down in PSModulePath. Windows PowerShell then loads
// PowerShell 7's Archive module, whose Expand-Archive fails on .NET Framework
// ("Cannot find an overload for ExtractToDirectory"), so the child gets
// Windows PowerShell's module folder only.
export function windowsExtractionInvocation(archive, destinationDir) {
  return {
    args: [
      "-NoProfile",
      "-NonInteractive",
      "-Command",
      "Expand-Archive -LiteralPath $env:DONUT_ZIP_ARCHIVE -DestinationPath $env:DONUT_ZIP_DESTINATION -Force",
    ],
    env: {
      ...process.env,
      PSModulePath: join(
        process.env.SystemRoot ?? "C:\\Windows",
        "System32",
        "WindowsPowerShell",
        "v1.0",
        "Modules",
      ),
      DONUT_ZIP_ARCHIVE: archive,
      DONUT_ZIP_DESTINATION: destinationDir,
    },
  };
}

function extractArchive(archive, destinationDir, windowsTarget) {
  if (windowsTarget) {
    const { args, env } = windowsExtractionInvocation(archive, destinationDir);
    const result = spawnSync("powershell", args, { stdio: "inherit", env });
    if (result.status !== 0) {
      throw new Error("Failed to extract the Xray-core archive");
    }
    // Upstream ships these lowercase inside its Windows archives.
    return {
      binary: join(destinationDir, "xray.exe"),
      license: join(destinationDir, "LICENSE"),
    };
  }

  const result = spawnSync(
    "unzip",
    ["-qq", "-j", archive, "xray", "LICENSE", "-d", destinationDir],
    { stdio: "inherit" },
  );
  if (result.status !== 0) {
    throw new Error("Failed to extract the Xray-core archive");
  }

  return {
    binary: join(destinationDir, "xray"),
    license: join(destinationDir, "LICENSE"),
  };
}

/// Attempts for the archive download. A release asset fetch is a network call
/// on every CI job, and a single transport error ("fetch failed") has taken
/// whole builds down. Retrying is safe because the checksum below is verified
/// on every attempt, so a truncated or substituted archive still cannot pass.
const DOWNLOAD_ATTEMPTS = 3;

export async function downloadVerifiedArchive(url, archive, expectedSha256) {
  let lastError;

  for (let attempt = 1; attempt <= DOWNLOAD_ATTEMPTS; attempt += 1) {
    try {
      const response = await fetch(url);
      if (!response.ok) {
        throw new Error(
          `Failed to download Xray-core (${response.status} ${response.statusText})`,
        );
      }

      // The response body is verified in memory and only then written out, so
      // bytes that fail the pinned digest never reach the file system at all.
      // Writing first and checking afterwards left an unverified archive on
      // disk for the rest of the attempt, and any later reader of that path
      // would have been trusting a plain network download.
      const payload = Buffer.from(await response.arrayBuffer());
      const actual = sha256(payload);
      if (actual !== expectedSha256) {
        throw new Error(
          `Xray-core checksum mismatch: expected ${expectedSha256}, got ${actual}`,
        );
      }
      writeFileSync(archive, payload);
      return;
    } catch (error) {
      lastError = error;
      if (attempt < DOWNLOAD_ATTEMPTS) {
        console.warn(
          `Xray-core download attempt ${attempt} failed (${error.message}); retrying`,
        );
        await new Promise((resolve) => setTimeout(resolve, attempt * 2000));
      }
    }
  }

  throw lastError;
}

export async function downloadXray(target = requestedTarget()) {
  // `target` comes from --target/$TARGET, and it decides the file this writes
  // into src-tauri/binaries. Only an own key of the pinned table is a target;
  // a plain lookup also answers for inherited names like `constructor`.
  if (!Object.hasOwn(XRAY_ASSETS, target)) {
    throw new Error(`Xray-core is not packaged for Rust target '${target}'`);
  }
  const asset = XRAY_ASSETS[target];

  const windowsTarget = target.includes("windows");
  const destinationDir = join(MANIFEST_DIR, "binaries");
  const destination = join(destinationDir, xrayBinaryName(target));
  const licenseDestination = join(destinationDir, XRAY_LICENSE_FILE);
  const marker = `${destination}.source.json`;

  if (
    existsSync(destination) &&
    existsSync(licenseDestination) &&
    existsSync(marker)
  ) {
    try {
      const source = JSON.parse(readFileSync(marker, "utf8"));
      if (
        source.version === XRAY_VERSION &&
        source.archiveSha256 === asset.sha256 &&
        source.binarySha256 === sha256File(destination) &&
        source.licenseSha256 === sha256File(licenseDestination)
      ) {
        return destination;
      }
    } catch {
      // A partial or older cache entry is replaced from the verified archive.
    }
  }

  mkdirSync(destinationDir, { recursive: true });
  const scratch = mkdtempSync(join(tmpdir(), "donut-xray-"));
  try {
    const archive = join(scratch, basename(asset.name));
    await downloadVerifiedArchive(
      xrayDownloadUrl(asset.name),
      archive,
      asset.sha256,
    );

    const extracted = extractArchive(archive, scratch, windowsTarget);
    if (!existsSync(extracted.binary) || !existsSync(extracted.license)) {
      throw new Error(
        "The Xray-core archive did not contain its executable and license",
      );
    }
    copyFileSync(extracted.binary, destination);
    copyFileSync(extracted.license, licenseDestination);
    if (!windowsTarget) {
      chmodSync(destination, 0o755);
    }
    writeFileSync(
      marker,
      `${JSON.stringify(
        {
          version: XRAY_VERSION,
          archiveSha256: asset.sha256,
          binarySha256: sha256File(destination),
          licenseSha256: sha256File(licenseDestination),
        },
        null,
        2,
      )}\n`,
    );
    console.log(`Downloaded Xray-core ${XRAY_VERSION} to ${destination}`);
    return destination;
  } finally {
    rmSync(scratch, { recursive: true, force: true });
  }
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  downloadXray().catch((error) => {
    console.error(error instanceof Error ? error.message : error);
    process.exit(1);
  });
}
