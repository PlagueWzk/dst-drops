(() => {
  if (location.hostname !== "search.bilibili.com") return [];
  const rooms = new Set();
  for (const link of document.links) {
    if (link.origin !== "https://live.bilibili.com" || !/^\/\d+\/?$/.test(link.pathname)) continue;
    const title = link.innerText || "";
    if (title.includes("直播中") && title.includes("饥荒")) rooms.add(link.pathname.split("/")[1]);
    if (rooms.size === 5) break;
  }
  return [...rooms];
})()
