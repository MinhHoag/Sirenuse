// Only consume the media clock of the active player, never wall-clock guesses.
function sample() {
  const media = [...document.querySelectorAll("audio,video")].find(el =>
    !el.paused && !el.ended && !el.seeking && el.readyState >= 2 &&
    Number.isFinite(el.duration) && el.duration > 0);
  if (!media || document.querySelector(".ad-showing")) return;
  const metadata = navigator.mediaSession?.metadata;
  const text = selector => document.querySelector(selector)?.textContent?.trim();
  const title = metadata?.title || text('ytmusic-player-bar .title, [data-testid="context-item-link"]');
  const artist = metadata?.artist || text('ytmusic-player-bar .byline a, [data-testid="context-item-info-artist"]');
  if (!title || !artist) return;
  chrome.runtime.sendMessage({
    title, artist, duration: Math.round(media.duration * 1000),
    position: Math.round(media.currentTime * 1000), rate: media.playbackRate
  }).catch(() => {});
}
const timer = setInterval(() => {
  if (!chrome.runtime?.id) clearInterval(timer);
  else sample();
}, 300);
