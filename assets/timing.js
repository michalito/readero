export const wait = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

/** The next drawn frame. A hidden window draws none, so do not count on it. */
export const nextFrame = () =>
  Promise.race([
    new Promise((resolve) => requestAnimationFrame(resolve)),
    wait(250),
  ]);

/** Layout has settled and the events it causes have been delivered. */
export const painted = async () => {
  await nextFrame();
  await nextFrame();
};
