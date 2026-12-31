import { useEffect } from "react";
import { streamUrl } from "@/api";

export function useTeamEvents(enabled: boolean, token: string, refresh: () => void, room?: string) {
  useEffect(() => {
    if (!enabled) return;
    let disposed = false;
    let socket: WebSocket | undefined;
    let timer: number | undefined;
    let backoff = 1000;
    let newest = 0;
    const reconnect = () => {
      if (disposed) return;
      timer = window.setTimeout(connect, backoff);
      backoff = Math.min(backoff * 2, 15000);
    };
    function connect() {
      if (disposed || !navigator.onLine || socket) return;
      window.clearTimeout(timer);
      try {
        const ws = new WebSocket(streamUrl());
        socket = ws;
        ws.onopen = () => {
          if (!disposed) ws.send(JSON.stringify({ type: "hello", token, since_seq: newest }));
        };
        ws.onmessage = event => {
          if (disposed || ws !== socket) return;
          let frame;
          try { frame = JSON.parse(event.data); } catch { return; }
          if (frame.type === "hello") {
            newest = frame.server_seq;
            backoff = 1000;
            refresh();
          } else if (frame.type === "event" && frame.seq > newest) {
            newest = frame.seq;
            if (frame.event?.startsWith("team.") && (!room || frame.payload?.team_id === room)) refresh();
          }
        };
        ws.onclose = () => {
          if (ws === socket) socket = undefined;
          reconnect();
        };
      } catch {
        reconnect();
      }
    }
    connect();
    window.addEventListener("online", connect);
    return () => {
      disposed = true;
      window.clearTimeout(timer);
      window.removeEventListener("online", connect);
      socket?.close();
    };
  }, [enabled, token, refresh, room]);
}
