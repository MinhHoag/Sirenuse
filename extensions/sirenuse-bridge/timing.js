// Some web players keep their audio element detached. Accept a millisecond
// seek slider only when the player explicitly reports that it is playing.
function clock() {
  const media = [...document.querySelectorAll("audio,video")].find(el =>
    !el.paused && !el.ended && !el.seeking && el.readyState >= 2 &&
    Number.isFinite(el.duration) && el.duration > 0);
  if (media) return {
    duration: Math.round(media.duration * 1000),
    position: Math.round(media.currentTime * 1000),
    rate: media.playbackRate
  };
  if (location.hostname !== "open.spotify.com" ||
      navigator.mediaSession?.playbackState !== "playing") return;
  const range = document.querySelector('[data-testid="playback-progressbar"] input[type="range"], [data-testid="progress-bar"] input[type="range"]');
  if (!range || Number(range.max) < 10000 || !Number.isFinite(range.valueAsNumber)) return;
  return {duration: Math.round(Number(range.max)), position: Math.round(range.valueAsNumber), rate: 1};
}

function sample() {
  if (document.querySelector(".ad-showing")) return;
  const timing = clock();
  if (!timing) return;
  const metadata = navigator.mediaSession?.metadata;
  const text = selector => document.querySelector(selector)?.textContent?.trim();
  const title = metadata?.title || text('ytmusic-player-bar .title, [data-testid="context-item-link"]');
  const artist = metadata?.artist || text('ytmusic-player-bar .byline a, [data-testid="context-item-info-artist"]');
  if (!title || !artist) return;
  chrome.runtime.sendMessage({title, artist, ...timing}).catch(() => {});
}
const timer = setInterval(() => {
  if (!chrome.runtime?.id) clearInterval(timer);
  else sample();
}, 300);
