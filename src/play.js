(() => {
  if (location.hostname !== "live.bilibili.com") return null;
  const video = [...document.querySelectorAll("video")]
    .sort((a, b) => b.clientWidth - a.clientWidth)[0];
  if (!video || video.ended) return null;
  video.muted = true;
  if (video.paused) video.play().catch(() => {});
  return video.paused || video.seeking || video.readyState < 2 ? null : video.currentTime;
})()
