self.addEventListener("install", event => event.waitUntil(self.skipWaiting()));
self.addEventListener("activate", event => event.waitUntil(self.clients.claim()));
self.addEventListener("push", event => {
  event.waitUntil(self.registration.showNotification("Wency", {
    body: "有新的任务动态", timestamp: Date.now(), tag: "wency-activity", icon: "/icon-192.png",
  }));
});
self.addEventListener("notificationclick", event => {
  event.notification.close();
  event.waitUntil((async () => {
    const destination="/notifications/open/"+Math.floor(event.notification.timestamp/1000);
    const list = await self.clients.matchAll({ type: "window", includeUncontrolled: true });
    const inbox = list.find(client => new URL(client.url).pathname === "/notifications");
    if (inbox) {
      const refreshed = await inbox.navigate(destination);
      if (refreshed) return refreshed.focus();
    }
    return self.clients.openWindow(destination);
  })());
});
