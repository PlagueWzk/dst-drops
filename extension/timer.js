function elapsed(previous, current) {
  if (!previous || !current || previous.video !== current.video) return 0;
  const wall = (current.at - previous.at) / 1000;
  const media = current.position - previous.position;
  if (wall > 5 || media <= 0 || media > wall + 0.5) return 0;
  return Math.min(wall, media);
}

function start() {
  const label = document.createElement("button");
  label.style.cssText = "position:fixed;bottom:16px;left:16px;z-index:2147483647;background:#153c36;color:white;padding:10px;border-radius:8px;cursor:pointer";
  label.title = "点击关闭并停止本次计时，刷新后归零";
  document.body.append(label);
  let seconds = 0;
  let previous;
  const room = location.pathname;
  const timer = setInterval(() => {
    if (location.pathname !== room) return stop();
    const video = [...document.querySelectorAll("video")]
      .filter(v => !v.paused && !v.seeking && !v.ended && v.readyState >= 2)
      .sort((a, b) => b.clientWidth - a.clientWidth)[0];
    const current = video && {video, position: video.currentTime, at: performance.now()};
    const delta = elapsed(previous, current);
    previous = current;
    seconds += delta;
    const time = Math.floor(seconds / 60) + ":" + String(Math.floor(seconds % 60)).padStart(2, "0");
    label.textContent = (delta ? "本次播放 " : "等待播放 ") + time + " · 平台进度和到账未知 ×";
  }, 1000);
  function stop() {
    clearInterval(timer);
    label.remove();
  }
  label.onclick = stop;
}

if (typeof document === "undefined") {
  module.exports = elapsed;
} else if (location.hash === "#dst-drops" && /^\/\d+\/?$/.test(location.pathname)) {
  document.addEventListener("DOMContentLoaded", start, {once: true});
}
