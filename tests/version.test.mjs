/* The version is written by hand in more than one place, so this keeps the
 * copies honest.
 *
 * package.json is what `npm test` reads and what the release workflow compares
 * against the tag. windows/rust/Cargo.toml is what the exe's Properties ->
 * Details shows, via build.rs. CHANGELOG.md is what a person reads. A release
 * that disagrees with any of them is a bug, and it used to be possible: the
 * files sat at 1.0.0 while the tags had reached 1.0.5.
 */

import test from 'node:test';
import assert from 'node:assert/strict';
import {readFileSync} from 'node:fs';
import {dirname, join} from 'node:path';
import {fileURLToPath} from 'node:url';

const root = join(dirname(fileURLToPath(import.meta.url)), '..');
const read = (name) => readFileSync(join(root, name), 'utf8');

const version = () => JSON.parse(read('package.json')).version;

test('package.json, metadata.json, Cargo.toml and the PowerShell script agree on the version', () => {
    const pkg = version();
    const metadata = JSON.parse(read('metadata.json'));
    assert.equal(metadata['version-name'], pkg, 'metadata.json version-name');

    for (const manifest of ['windows/rust/Cargo.toml', 'macos/rust/Cargo.toml']) {
        const cargo = read(manifest).match(/^version = "(.*)"/m);
        assert.ok(cargo, `${manifest} has no version line`);
        assert.equal(cargo[1], pkg, manifest);
    }

    const ps = read('windows/DeepSeekPriceClock.ps1').match(/\$script:Version = '([^']+)'/);
    assert.ok(ps, 'PowerShell script has no version line');
    assert.equal(ps[1], pkg, 'windows/DeepSeekPriceClock.ps1');
});

test('the changelog has an entry for the current version', () => {
    const pkg = version();
    const heading = new RegExp(`^## ${pkg.replaceAll('.', '\\.')}(\\s|$)`, 'm');
    assert.match(read('CHANGELOG.md'), heading);
});

test('the version is a plain X.Y.Z', () => {
    assert.match(version(), /^\d+\.\d+\.\d+$/);
});
