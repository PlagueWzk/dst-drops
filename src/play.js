(() => {
  if (location.hostname !== "live.bilibili.com") return null;
  const videos = document.getElementsByTagName("video");
  const video = videos.length === 1 ? videos[0] :
    [...videos].sort((a, b) => b.clientWidth - a.clientWidth)[0];
  if (!video || video.ended) return null;
  if (!video.muted) video.muted = true;
  if (video.paused) video.play().catch(() => {});
  if (!document.getElementById("dst-light")) {
    const style = document.createElement("style");
    style.id = "dst-light";
    style.textContent = `
      *, *::before, *::after { animation: none !important; transition: none !important }
      .web-player-danmaku, .gift-planet-runtime, .gift-menu-root,
      .gift-control-section, .danmaku-item-container { display: none !important }
      #aside-area, #chat-items, #gift-control-vm, #room-info-ctnr,
      #room-background, #sections-vm, #live-room-app .right-container {
        content-visibility: hidden !important;
      }
      body { visibility: hidden !important }
      video { visibility: visible !important }
    `;
    document.head.append(style);
  }
  // 画质菜单在播放器首次交互后才挂载，找不到时保留官方默认播放。
  // 切换画质会替换 video，按页面限制尝试次数。
  const state = document.getElementById("dst-light").dataset;
  if (video.readyState >= 2 && Number(state.tries || 0) < 14) {
    const sample = Number(state.tries || 0) + 1;
    state.tries = sample;
    // 有时菜单先选中低画质，起播后播放器又切回默认档。给切流留出时间。
    const target = Number(state.quality);
    const actual = Math.min(video.videoWidth, video.videoHeight);
    // 等官方播放器完成初始自动选档，再展开画质菜单。
    if (sample >= 3 && (!target || (actual > target && sample >= Number(state.retryAt)))) {
      video.dispatchEvent(new MouseEvent("mousemove", {bubbles:true, clientX:200, clientY:130}));
      const menu = document.querySelector(".quality-wrap");
      menu?.dispatchEvent(new MouseEvent("mouseenter", {bubbles:true}));
      menu?.dispatchEvent(new MouseEvent("mouseover", {bubbles:true}));
      const choices = [...document.querySelectorAll(".quality-wrap .list-it")]
        .map(item => ({item, height: Number(item.textContent.trim().match(/^(\d+)P/i)?.[1])}))
        .filter(choice => choice.height > 0);
      const lowest = choices.sort((a,b) => a.height - b.height)[0];
      if (lowest) {
        state.quality = lowest.height;
        state.retryAt = sample + 5;
        if (!lowest.item.classList.contains("selected") || actual > lowest.height) lowest.item.click();
        menu.dispatchEvent(new MouseEvent("mouseleave"));
      }
    }
  }
  return video.paused || video.seeking || video.readyState < 2 ? null : video.currentTime;
})()
