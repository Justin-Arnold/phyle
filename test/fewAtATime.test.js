import test from 'node:test';
import assert from 'node:assert/strict';
import { fewAtATime } from '../src/utils/fewAtATime.js';

function deferred() {
  let resolve;
  let reject;
  const promise = new Promise((done, fail) => {
    resolve = done;
    reject = fail;
  });
  return { promise, resolve, reject };
}

const settle = () => new Promise((resolve) => setImmediate(resolve));

test('no more than the limit run at once, and the rest go in order', async () => {
  const run = fewAtATime(2);
  const started = [];
  const gates = [deferred(), deferred(), deferred(), deferred()];
  const results = gates.map((gate, index) =>
    run(async () => {
      started.push(index);
      return gate.promise;
    }),
  );

  await settle();
  assert.deepEqual(started, [0, 1]);

  gates[1].resolve('b');
  assert.equal(await results[1], 'b');
  await settle();
  assert.deepEqual(started, [0, 1, 2]);

  gates[0].resolve('a');
  gates[2].resolve('c');
  gates[3].resolve('d');
  assert.deepEqual(await Promise.all(results), ['a', 'b', 'c', 'd']);
  assert.deepEqual(started, [0, 1, 2, 3]);
});

test('a failed task passes its turn on and keeps its error', async () => {
  const run = fewAtATime(1);
  const failing = run(async () => {
    throw new Error('no such file');
  });
  const next = run(async () => 'next');

  await assert.rejects(failing, /no such file/);
  assert.equal(await next, 'next');
});

test('a task that comes while one finishes never makes it run over the limit', async () => {
  const run = fewAtATime(1);
  let running = 0;
  let most = 0;
  const task = async () => {
    running += 1;
    most = Math.max(most, running);
    await settle();
    running -= 1;
  };

  const first = run(task);
  const second = run(task);
  await first;
  const third = run(task);
  await Promise.all([second, third]);

  assert.equal(most, 1);
});
