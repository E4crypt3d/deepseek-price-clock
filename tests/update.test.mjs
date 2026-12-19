/* Tests for update.js: the version parsing and release-tag helpers used by the
 * GNOME extension's background/manual GitHub update check. */

import test from 'node:test';
import assert from 'node:assert/strict';
import {
    bundleUrl,
    compareVersions,
    isNewer,
    parseVersion,
    releaseTag,
} from '../update.js';

test('versions compare numerically, not lexically', () => {
    assert.equal(compareVersions('v1.10.0', '1.9.9'), 1);
    assert.equal(compareVersions('1.3.0', '1.2.9'), 1);
    assert.equal(compareVersions('1.2.0', '1.2.0'), 0);
    assert.equal(compareVersions('v1.2.0', '1.2.1'), -1);
    assert.equal(compareVersions('v1.2', '1.2.0'), 0);
    assert.ok(isNewer('v1.3.0', '1.2.0'));
    assert.ok(!isNewer('1.2.0', '1.2.0'));
});

test('malformed versions are rejected rather than guessed', () => {
    assert.equal(parseVersion('nightly'), null);
    assert.equal(parseVersion('1.2.x'), null);
    assert.equal(compareVersions('1.2', 'nope'), null);
    assert.ok(!isNewer('nope', '1.2.0'));
    assert.ok(!isNewer('v1.2.0', 'nope'));
});

test('release JSON tag is extracted and validated', () => {
    const json = JSON.stringify({tag_name: 'v1.3.0', name: 'Release 1.3.0'});
    assert.equal(releaseTag(json), 'v1.3.0');
    assert.equal(releaseTag('{"tag_name":"1.4.0"}'), '1.4.0');
    assert.equal(releaseTag('{"title":"no tag"}'), null);
    assert.equal(releaseTag('{"tag_name":"not-a-version"}'), null);
    assert.equal(releaseTag('not json'), null);
});

test('bundle URL points at the release asset', () => {
    assert.equal(
        bundleUrl('v1.3.0'),
        'https://github.com/E4crypt3d/deepseek-price-clock/releases/download/v1.3.0/deepseek-price-clock@e4crypt3d.github.io.shell-extension.zip'
    );
});
