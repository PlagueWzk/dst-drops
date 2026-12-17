function candidates(links) {
  const ids = new Set();
  for (const link of links) {
    if (link.origin !== "https://live.bilibili.com" || !/^\/\d+\/?$/.test(link.pathname)) continue;
    const title = link.innerText || "";
    if (title.includes("直播中") && title.includes("饥荒")) ids.add(link.pathname.split("/")[1]);
    if (ids.size === 5) break;
  }
  return [...ids];
}

async function findRoom() {
  const label = document.createElement("div");
  label.style.cssText = "position:fixed;bottom:16px;left:16px;z-index:2147483647;background:#153c36;color:white;padding:12px;border-radius:8px";
  label.textContent = "正在查找饥荒直播，掉落资格需另行核实…";
  document.body.append(label);
  for (let i = 0; i < 20; i++) {
    if (location.hash !== "#dst-drops-find") return label.remove();
    const ids = candidates(document.links);
    if (ids.length) {
      try {
        const {room, failed} = await chrome.runtime.sendMessage(ids);
        if (location.hash !== "#dst-drops-find") return label.remove();
        if (room) location.replace("https://live.bilibili.com/" + room + "#dst-drops");
        else label.textContent = `未找到匹配房间，${failed} 个查询失败。请手动选择。`;
      } catch {
        label.textContent = "无法查询房间，请检查扩展权限。";
      }
      return;
    }
    await new Promise(resolve => setTimeout(resolve, 500));
  }
  label.textContent = "未识别到正在直播的饥荒房间，请手动选择。";
}

if (typeof document === "undefined") {
  module.exports = candidates;
} else if (location.hash === "#dst-drops-find" && new URLSearchParams(location.search).get("keyword") === "饥荒") {
  findRoom();
}
