import {
  createPublicKey,
  generateKeyPairSync,
  type KeyObject,
  verify,
} from "node:crypto";
import {
  chmodSync,
  mkdirSync,
  readdirSync,
  readFileSync,
  statSync,
  writeFileSync,
} from "node:fs";
import { join } from "node:path";
import { describe, expect, test } from "vitest";
import { temporaryDirectory } from "./temporary-directory.test-helper.js";
import {
  testSigningKey,
  writeFiles,
  writeTestKey,
} from "./update.test-helper.js";
import { generateKey, publicKeyText, readSigningKey } from "./update-keys.js";
import { UpdateError } from "./update-manifest.js";
import { writePackage } from "./update-package.js";
import {
  LATEST_FILE,
  latestText,
  parseLatest,
  publish,
} from "./update-source.js";

/** A package `tansy build` would write for `sequence`, and its directory. */
function packageOf(root: string, sequence: number): string {
  const out = join(root, `package-${sequence}`);
  writeFiles(root, { [`app-${sequence}/assets/logo.png`]: `logo ${sequence}` });
  writePackage(out, {
    app: "com.example.notes",
    sequence,
    runner: { protocol: 54, hostInterface: 3 },
    bundle: Buffer.from(`globalThis.build = ${sequence};\n`),
    assets: join(root, `app-${sequence}/assets`),
  });
  return out;
}

describe("latest.json", () => {
  test("has one text form, which reads back as itself", () => {
    const text = latestText({ sequence: 12, path: "12" });
    expect(text).toBe('{"format":1,"sequence":12,"path":"12"}\n');
    expect(parseLatest(text)).toEqual({ sequence: 12, path: "12" });
  });

  test.each([
    "",
    "[]\n",
    '{"format":2,"sequence":12,"path":"12"}\n',
    '{"format":1,"sequence":0,"path":"0"}\n',
    '{"format":1,"sequence":12,"path":"../12"}\n',
    '{"format":1,"sequence":12,"path":"12","extra":1}\n',
    '{"format":1,"sequence":99,"sequence":12,"path":"12"}\n',
    '{ "format": 1, "sequence": 12, "path": "12" }\n',
    '{"format":1,"sequence":12,"path":"12"}',
  ])("%j is refused", (text) => {
    expect(() => parseLatest(text)).toThrow(UpdateError);
  });
});

describe("publish", () => {
  test("adds the signed package as <sequence>/ and points latest.json at it", () => {
    const root = temporaryDirectory();
    const source = join(root, "source");
    const key = testSigningKey();
    const published = publish(packageOf(root, 1), key, source);
    expect(published).toEqual({
      sequence: 1,
      directory: join(source, "1"),
      publicKey: publicKeyText(key),
    });
    publish(packageOf(root, 5), key, source);
    expect(readdirSync(source).sort()).toEqual(["1", "5", LATEST_FILE]);
    expect(readFileSync(join(source, LATEST_FILE), "utf8")).toBe(
      latestText({ sequence: 5, path: "5" }),
    );
    const directory = join(source, "5");
    expect(readdirSync(directory, { recursive: true }).sort()).toEqual([
      "assets",
      "assets/logo.png",
      "bundle.js",
      "manifest.json",
      "manifest.sig",
    ]);
    const manifest = readFileSync(join(directory, "manifest.json"));
    expect(manifest).toEqual(
      readFileSync(join(root, "package-5/manifest.json")),
    );
    const signature = readFileSync(join(directory, "manifest.sig"), "utf8");
    expect(signature).toMatch(/^[A-Za-z0-9+/]{86}==\n$/);
    expect(
      verify(
        null,
        manifest,
        createPublicKey(key),
        Buffer.from(signature, "base64"),
      ),
    ).toBe(true);
    expect(readFileSync(join(directory, "assets/logo.png"), "utf8")).toBe(
      "logo 5",
    );
  });

  test("a sequence at or below latest.json's is refused, and the source stays as it was", () => {
    const root = temporaryDirectory();
    const source = join(root, "source");
    publish(packageOf(root, 4), testSigningKey(), source);
    for (const sequence of [3, 4])
      expect(() =>
        publish(
          packageOf(temporaryDirectory(), sequence),
          testSigningKey(),
          source,
        ),
      ).toThrow(
        `the package is sequence ${sequence}, but ${join(source, LATEST_FILE)} is at 4 already; build with a higher --sequence`,
      );
    expect(readdirSync(source).sort()).toEqual(["4", LATEST_FILE]);
  });

  test("a sequence whose directory exists is refused", () => {
    const root = temporaryDirectory();
    const source = join(root, "source");
    mkdirSync(join(source, "2"), { recursive: true });
    expect(() => publish(packageOf(root, 2), testSigningKey(), source)).toThrow(
      `${join(source, "2")} already exists; a sequence is published once`,
    );
    expect(readdirSync(source)).toEqual(["2"]);
  });

  test("a latest.json tansy publish did not write is refused, and kept", () => {
    const root = temporaryDirectory();
    const source = join(root, "source");
    writeFiles(source, { [LATEST_FILE]: '{"sequence": 1}' });
    expect(() => publish(packageOf(root, 2), testSigningKey(), source)).toThrow(
      "latest.json is not one tansy publish wrote",
    );
    expect(readdirSync(source)).toEqual([LATEST_FILE]);
  });

  test("a package whose files no longer match is not signed, and nothing is published", () => {
    const root = temporaryDirectory();
    const source = join(root, "source");
    const out = packageOf(root, 2);
    writeFileSync(join(out, "assets/logo.png"), "LOGO 2");
    expect(() => publish(out, testSigningKey(), source)).toThrow(
      "assets/logo.png does not have the sha256 the manifest states",
    );
    expect(readdirSync(source)).toEqual([]);
  });
});

test("a source that cannot be written ends in one UpdateError line", () => {
  const root = temporaryDirectory();
  const source = join(root, "source");
  mkdirSync(source);
  chmodSync(source, 0o500);
  try {
    expect(() => publish(packageOf(root, 1), testSigningKey(), source)).toThrow(
      new UpdateError(`publishing into ${source} failed (EACCES)`),
    );
  } finally {
    chmodSync(source, 0o700);
  }
});

describe("keys", () => {
  test("keygen writes a PKCS#8 PEM only its owner can read, and returns the runner's key text", () => {
    const path = join(temporaryDirectory(), "update.pem");
    const publicKey = generateKey(path);
    expect(statSync(path).mode & 0o777).toBe(0o600);
    const pem = readFileSync(path, "utf8");
    expect(pem).toMatch(/^-----BEGIN PRIVATE KEY-----\n/);
    const key = readSigningKey(path);
    expect(publicKey).toBe(publicKeyText(key));
    expect(publicKey).toMatch(/^[A-Za-z0-9+/]{43}=$/);
  });

  test("keygen never replaces a file", () => {
    const path = join(temporaryDirectory(), "update.pem");
    writeFileSync(path, "mine");
    expect(() => generateKey(path)).toThrow(
      `${path} already exists; keygen never replaces a key`,
    );
    expect(readFileSync(path, "utf8")).toBe("mine");
  });

  test("the public key text is the raw 32 bytes in padded base64", () => {
    const der = createPublicKey(testSigningKey()).export({
      type: "spki",
      format: "der",
    });
    expect(publicKeyText(testSigningKey())).toBe(
      der.subarray(-32).toString("base64"),
    );
    expect(publicKeyText(testSigningKey())).toBe(
      "DXVQdU4IAKXSN+71gmA1dmubPloVhoqUCrKJlYeI47A=",
    );
  });

  test.each<[string, (directory: string) => string, string]>([
    [
      "not there",
      (directory) => join(directory, "none.pem"),
      "cannot read the key",
    ],
    [
      "not a private key",
      (directory) => {
        const path = join(directory, "key.pub");
        writeFileSync(
          path,
          createPublicKey(testSigningKey()).export({
            type: "spki",
            format: "pem",
          }),
        );
        return path;
      },
      "is not a PEM private key; make one with tansy keygen",
    ],
    [
      "an EC key",
      (directory) => {
        const path = join(directory, "ec.pem");
        const { privateKey }: { privateKey: KeyObject } = generateKeyPairSync(
          "ec",
          { namedCurve: "prime256v1" },
        );
        writeFileSync(
          path,
          privateKey.export({ type: "pkcs8", format: "pem" }),
        );
        return path;
      },
      "is not an Ed25519 key (ec); make one with tansy keygen",
    ],
  ])("a key file that is %s is refused", (_, make, message) => {
    expect(() => readSigningKey(make(temporaryDirectory()))).toThrow(message);
  });

  test("the test key reads back as itself", () => {
    const key = readSigningKey(writeTestKey(temporaryDirectory()));
    expect(publicKeyText(key)).toBe(publicKeyText(testSigningKey()));
  });
});
