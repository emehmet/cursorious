// The way of a picture from Chrome to the agent, with the switch of the user on.
import { sizeOf } from './shot.js';

export const isReal = true;
/** For this run only. Nothing is written to the settings. */
export const settings = ['-allowImages', 'YES'];

export default async ({ agent, ok, quiet, site }) => {
  agent.say(['“Google Chrome” uygulamasını', true], ['use “Google Chrome”', true], [`“${site}”`, true]);
  await quiet('a new tab gives its page and a picture', () => agent.call('do', { tab: 'new', url: `${site}/agent.html`, image: true }), result => {
    if (!result.picture) return result;
    const [width] = sizeOf(result.picture);
    // A pixel for each point, unless the page is large.
    return (result.image_scale === width / result.size[0] && result.image_scale <= 1 && width <= 1500) || [width, result.size, result.image_scale];
  });
  const secret = await agent.call('do', { tab: 'new', url: `${site}/secrets.html`, image: true });
  ok('with a secret in view there is only the page', !secret.picture && secret.title === 'Secrets' && /secret/.test(secret.image_error) &&
    !/hunter|998877/.test(secret.image_error), secret.image_error);
};
