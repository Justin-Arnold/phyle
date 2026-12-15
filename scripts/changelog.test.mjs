import assert from 'node:assert/strict';
import test from 'node:test';
import { compareVersions, readRelease } from '../changelog/model.ts';
import { checkDocs, checkTag, history, markdown } from './changelog.mjs';

const patch = { title: 'Update', date: '2026-12-14', fixes: [{title: 'Search', description: 'A fix.'}] };
const release = readRelease('0.2.1', patch);

test('numeric version order and strict stable tags', () => {
  assert.ok(compareVersions('0.10.0', '0.9.9') > 0);
  checkTag('v0.2.1', ['0.2.1'], [release]);
  for (const tag of ['0.2.1', 'v0.2', 'v0.2.1-rc1', 'v0.2.01']) {
    assert.throws(() => checkTag(tag, [], [release]));
  }
  assert.throws(() => checkTag('v0.2.1', ['0.2.1', '0.2.0'], [release]));
  assert.throws(() => checkTag('v0.2.1', ['0.2.1'], []));
  assert.throws(() => checkTag('v0.2.0', ['0.2.0'], [release]));
});

test('entries require valid dates, known categories and complete features', () => {
  for (const bad of [{date:'2026-02-30'}, {fixes:[]}, {title:''}, {new:[]}, {features:patch.fixes},
    {features:[{...patch.fixes[0], docs:'//elsewhere/'}]}]) {
    assert.throws(() => readRelease('0.2.1', {...patch, ...bad}));
  }
});

test('historical entries render separately with absolute links and no empty sections', () => {
  const releases = history();
  const initial = markdown(releases.find(r => r.version === '0.1.0'));
  assert.match(initial, /https:\/\/phyle\.lab118\.xyz\/docs\/remotes\/#add-a-remote/);
  assert.doesNotMatch(initial, /## Fixes|Website and documentation/);
  assert.doesNotMatch(markdown(releases.find(r => r.version === '0.1.1')), /## New features/);
  assert.throws(() => checkDocs(releases, () => ''), /Broken changelog link/);
  assert.throws(() => checkDocs(releases, () => '<html>'), /Broken changelog link/);
});
