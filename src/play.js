(() => {
  if (location.hostname !== "live.bilibili.com") return null;
  const video = [...document.querySelectorAll("video")]
    .sort((a, b) => b.clientWidth - a.clientWidth)[0];
  if (!video || video.ended) return null;
  video.muted = true;
  if (video.paused) video.play().catch(() => {});
  if (!document.getElementById("dst-light")) {
    const style = document.createElement("style");
    style.id = "dst-light";
    style.textContent = `
      *, *::before, *::after { animation: none !important; transition: none !important }
      .web-player-danmaku, .gift-planet-runtime, .gift-menu-root,
      .gift-control-section, .danmaku-item-container { display: none !important }
      body { visibility: hidden !important }
      video { visibility: visible !important }
    `;
    document.head.append(style);
  }
  // 画质菜单在播放器首次交互后才挂载，找不到时保留官方默认播放。
  if (video.readyState >= 2 && !video.dataset.dstQuality) {
    const tries = Number(video.dataset.dstTries || 0);
    if (tries < 12) {
      video.dataset.dstTries = tries + 1;
      video.dispatchEvent(new MouseEvent("mousemove", {bubbles:true, clientX:200, clientY:130}));
      const menu = document.querySelector(".quality-wrap");
      menu?.dispatchEvent(new MouseEvent("mouseenter", {bubbles:true}));
      menu?.dispatchEvent(new MouseEvent("mouseover", {bubbles:true}));
      const choices = [...document.querySelectorAll(".quality-wrap .list-it")]
        .map(item => ({item, height: Number(item.textContent.trim().match(/^(\d+)P/i)?.[1])}))
        .filter(choice => choice.height > 0);
      const lowest = choices.sort((a,b) => a.height - b.height)[0];
      if (lowest) {
        video.dataset.dstQuality = lowest.height;
        if (!lowest.item.classList.contains("selected")) lowest.item.click();
        menu.dispatchEvent(new MouseEvent("mouseleave"));
      }
    }
  }
  return video.paused || video.seeking || video.readyState < 2 ? null : video.currentTime;
})()
