// Runs async tasks at most `limit` at a time. The others wait their turn, in
// the order they came, and a finished task hands its turn to the next one.
export function fewAtATime(limit) {
  let running = 0;
  const waiting = [];

  return async function run(task) {
    if (running < limit) {
      running += 1;
    } else {
      await new Promise((resolve) => waiting.push(resolve));
    }

    try {
      return await task();
    } finally {
      const next = waiting.shift();
      if (next) {
        next();
      } else {
        running -= 1;
      }
    }
  };
}
