async function selectRoom(ids) {
  let failed = 0;
  for (const id of ids) {
    try {
      const response = await fetch("https://api.live.bilibili.com/room/v1/Room/get_info?room_id=" + id,
        {credentials: "omit", signal: AbortSignal.timeout(5000)});
      const {code, data} = await response.json();
      if (code !== 0 || !data) {
        failed++;
        continue;
      }
      if (data.live_status === 1 && data.area_id === 218 && Number.isSafeInteger(data.room_id) && data.room_id > 0) {
        return {room: data.room_id};
      }
    } catch {
      failed++;
    }
  }
  return {failed};
}

if (typeof chrome === "undefined") {
  module.exports = selectRoom;
} else {
  chrome.runtime.onMessage.addListener((ids, sender, reply) => {
    if (!sender.url?.startsWith("https://search.bilibili.com/live") || !Array.isArray(ids)) return;
    selectRoom(ids.filter(id => /^\d+$/.test(id)).slice(0, 5)).then(reply);
    return true;
  });
}
