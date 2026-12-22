(function () {
  "use strict";

  const WEBRTC_TIMEOUT_MS = 8500;
  const ICE_GATHER_TIMEOUT_MS = 1500;
  const BACKOFF_STEPS_MS = [2000, 4000, 8000, 15000];

  class RustEyeStreamPlayer {
    constructor(videoEl, camera, options = {}) {
      this.videoEl = videoEl;
      this.camera = camera;
      this.profile = options.profile || "sub";
      this.preferMode = options.preferMode || "auto";
      this.autoReconnect = options.autoReconnect !== false;
      this.onStateChange = typeof options.onStateChange === "function" ? options.onStateChange : () => {};

      this.pc = null;
      this.hls = null;
      this.whepSessionUrl = null;
      this.abortController = null;
      this.startupTimer = null;
      this.reconnectTimer = null;
      this.retryCount = 0;
      this.protocol = this.preferMode === "hls" ? "hls" : "webrtc";
      this.destroyed = false;
      this.generation = 0;
      this.boundPlaying = () => this._handlePlaying();
      this.boundWaiting = () => this._handleWaiting();
      this.boundError = () => this._handleVideoError();

      this.videoEl.addEventListener("playing", this.boundPlaying);
      this.videoEl.addEventListener("waiting", this.boundWaiting);
      this.videoEl.addEventListener("error", this.boundError);
    }

    resolvedProfile() {
      if (this.profile === "sub" && !this.camera.has_sub_stream) {
        return "main";
      }
      return this.profile;
    }

    start() {
      if (this.destroyed) return;
      this.retryCount = 0;
      this.protocol = this.preferMode === "hls" ? "hls" : "webrtc";
      this._connect(false);
    }

    reconnect() {
      if (this.destroyed) return;
      this._clearTimers();
      this.retryCount = 0;
      this.protocol = this.preferMode === "hls" ? "hls" : "webrtc";
      this._connect(true);
    }

    switchProfile(newProfile) {
      if (this.destroyed || this.profile === newProfile) return;
      this.profile = newProfile;
      this.reconnect();
    }

    setPreferMode(newMode) {
      if (this.destroyed || this.preferMode === newMode) return;
      this.preferMode = newMode;
      this.reconnect();
    }

    setAutoReconnect(enabled) {
      this.autoReconnect = enabled;
      if (!enabled && this.reconnectTimer) {
        clearTimeout(this.reconnectTimer);
        this.reconnectTimer = null;
      }
    }

    async captureFrameBlob() {
      const video = this.videoEl;
      if (video && video.readyState >= 2 && video.videoWidth > 0 && video.videoHeight > 0) {
        try {
          const canvas = document.createElement("canvas");
          canvas.width = video.videoWidth;
          canvas.height = video.videoHeight;
          const ctx = canvas.getContext("2d");
          ctx.drawImage(video, 0, 0, canvas.width, canvas.height);
          const blob = await new Promise((resolve) => canvas.toBlob(resolve, "image/jpeg", 0.92));
          if (blob) return blob;
        } catch (_) {
          // Fall through to server-side ffmpeg snapshot
        }
      }

      const profile = this.resolvedProfile();
      const baseSnapshot = this.camera.snapshot_url
        ? this.camera.snapshot_url.split("?")[0]
        : `/api/cameras/${encodeURIComponent(this.camera.id)}/snapshot`;
      const resp = await fetch(`${baseSnapshot}?profile=${profile}`, {
        credentials: "same-origin",
      });
      if (!resp.ok) {
        throw new Error("Gagal mengambil snapshot dari kamera");
      }
      return await resp.blob();
    }

    destroy() {
      this.destroyed = true;
      this.generation += 1;
      this._clearTimers();
      this._teardownTransport();
      this.videoEl.removeEventListener("playing", this.boundPlaying);
      this.videoEl.removeEventListener("waiting", this.boundWaiting);
      this.videoEl.removeEventListener("error", this.boundError);
      try {
        this.videoEl.pause();
        this.videoEl.srcObject = null;
        this.videoEl.removeAttribute("src");
        this.videoEl.load();
      } catch (_) {}
    }

    _emit(status, detail = "") {
      this.onStateChange({
        status,
        protocol: this.protocol,
        profile: this.resolvedProfile(),
        detail,
      });
    }

    _clearTimers() {
      if (this.startupTimer) {
        clearTimeout(this.startupTimer);
        this.startupTimer = null;
      }
      if (this.reconnectTimer) {
        clearTimeout(this.reconnectTimer);
        this.reconnectTimer = null;
      }
    }

    _teardownTransport() {
      if (this.abortController) {
        this.abortController.abort();
        this.abortController = null;
      }
      if (this.whepSessionUrl) {
        const sessionUrl = this.whepSessionUrl;
        this.whepSessionUrl = null;
        fetch(sessionUrl, { method: "DELETE", credentials: "same-origin" }).catch(() => {});
      }
      if (this.pc) {
        try {
          this.pc.onconnectionstatechange = null;
          this.pc.oniceconnectionstatechange = null;
          this.pc.ontrack = null;
          this.pc.close();
        } catch (_) {}
        this.pc = null;
      }
      if (this.hls) {
        try {
          this.hls.destroy();
        } catch (_) {}
        this.hls = null;
      }
      try {
        this.videoEl.srcObject = null;
      } catch (_) {}
    }

    _connect(isRetry) {
      if (this.destroyed) return;
      this.generation += 1;
      const gen = this.generation;
      this._clearTimers();
      this._teardownTransport();

      this._emit(isRetry ? "reconnecting" : "connecting");

      if (this.protocol === "webrtc" && typeof RTCPeerConnection !== "undefined") {
        this._startWhep(gen);
      } else {
        this.protocol = "hls";
        this._startHls(gen);
      }
    }

    async _startWhep(gen) {
      const profile = this.resolvedProfile();
      const whepUrl = `/stream/whep/${encodeURIComponent(this.camera.id)}/${profile}`;
      const controller = new AbortController();
      this.abortController = controller;

      this.startupTimer = setTimeout(() => {
        if (this.destroyed || gen !== this.generation) return;
        this._fallbackToHls(gen, "WebRTC timeout, beralih ke HLS...");
      }, WEBRTC_TIMEOUT_MS);

      try {
        const pc = new RTCPeerConnection({
          iceServers: [{ urls: "stun:stun.l.google.com:19302" }],
        });
        this.pc = pc;

        pc.addTransceiver("video", { direction: "recvonly" });
        pc.addTransceiver("audio", { direction: "recvonly" });

        pc.ontrack = (event) => {
          if (this.destroyed || gen !== this.generation) return;
          if (event.streams && event.streams[0]) {
            this.videoEl.srcObject = event.streams[0];
          } else {
            const stream = this.videoEl.srcObject instanceof MediaStream ? this.videoEl.srcObject : new MediaStream();
            stream.addTrack(event.track);
            this.videoEl.srcObject = stream;
          }
          this.videoEl.play().catch(() => {});
        };

        pc.onconnectionstatechange = () => {
          if (this.destroyed || gen !== this.generation) return;
          const st = pc.connectionState;
          if (st === "connected") {
            if (this.startupTimer) {
              clearTimeout(this.startupTimer);
              this.startupTimer = null;
            }
            this.retryCount = 0;
            this._emit("live");
          } else if (st === "failed") {
            this._fallbackToHls(gen, "Koneksi WebRTC gagal, beralih ke HLS...");
          } else if (st === "disconnected") {
            this._emit("reconnecting", "Koneksi WebRTC terputus sementara");
          }
        };

        const offer = await pc.createOffer();
        if (this.destroyed || gen !== this.generation) return;
        await pc.setLocalDescription(offer);
        await this._waitIceGathering(pc);
        if (this.destroyed || gen !== this.generation) return;

        const resp = await fetch(whepUrl, {
          method: "POST",
          credentials: "same-origin",
          headers: { "Content-Type": "application/sdp" },
          body: pc.localDescription.sdp,
          signal: controller.signal,
        });

        if (this.destroyed || gen !== this.generation) return;

        if (!resp.ok) {
          throw new Error(`WHEP status ${resp.status}`);
        }

        const location = resp.headers.get("Location");
        if (location) {
          this.whepSessionUrl = location;
        }

        const answerSdp = await resp.text();
        if (this.destroyed || gen !== this.generation) return;

        await pc.setRemoteDescription({ type: "answer", sdp: answerSdp });
      } catch (err) {
        if (this.destroyed || gen !== this.generation || (err && err.name === "AbortError")) {
          return;
        }
        this._fallbackToHls(gen, "WebRTC tidak tersedia, memakai HLS fallback");
      }
    }

    _waitIceGathering(pc) {
      if (pc.iceGatheringState === "complete") {
        return Promise.resolve();
      }
      return new Promise((resolve) => {
        let done = false;
        const finish = () => {
          if (done) return;
          done = true;
          clearTimeout(timer);
          pc.removeEventListener("icegatheringstatechange", onChange);
          resolve();
        };
        const onChange = () => {
          if (pc.iceGatheringState === "complete") finish();
        };
        const timer = setTimeout(finish, ICE_GATHER_TIMEOUT_MS);
        pc.addEventListener("icegatheringstatechange", onChange);
      });
    }

    _fallbackToHls(gen, detail) {
      if (this.destroyed || gen !== this.generation) return;
      this.protocol = "hls";
      this._emit("reconnecting", detail);
      this._connect(true);
    }

    _startHls(gen) {
      const profile = this.resolvedProfile();
      const hlsUrl = `/stream/hls/${encodeURIComponent(this.camera.id)}/${profile}/index.m3u8`;

      this.startupTimer = setTimeout(() => {
        if (this.destroyed || gen !== this.generation) return;
        this._scheduleReconnect("Stream HLS timeout");
      }, 15000);

      if (typeof window.Hls !== "undefined" && window.Hls.isSupported()) {
        const hls = new window.Hls({
          lowLatencyMode: true,
          liveSyncDurationCount: 2,
          liveMaxLatencyDurationCount: 5,
          maxBufferLength: 6,
          enableWorker: true,
          xhrSetup: (xhr) => {
            xhr.withCredentials = true;
          },
        });
        this.hls = hls;

        hls.on(window.Hls.Events.MANIFEST_PARSED, () => {
          if (this.destroyed || gen !== this.generation) return;
          this.videoEl.play().catch(() => {});
        });

        hls.on(window.Hls.Events.ERROR, (_event, data) => {
          if (this.destroyed || gen !== this.generation) return;
          if (!data || !data.fatal) return;
          if (data.type === window.Hls.ErrorTypes.MEDIA_ERROR) {
            try {
              hls.recoverMediaError();
              return;
            } catch (_) {}
          }
          this._scheduleReconnect("Stream HLS terputus");
        });

        hls.loadSource(hlsUrl);
        hls.attachMedia(this.videoEl);
      } else if (this.videoEl.canPlayType("application/vnd.apple.mpegurl")) {
        this.videoEl.src = hlsUrl;
        this.videoEl.play().catch(() => {});
      } else {
        this._clearTimers();
        this._emit("offline", "Browser tidak mendukung WebRTC maupun HLS");
      }
    }

    _handlePlaying() {
      if (this.destroyed) return;
      if (this.startupTimer) {
        clearTimeout(this.startupTimer);
        this.startupTimer = null;
      }
      this.retryCount = 0;
      this._emit("live");
    }

    _handleWaiting() {
      if (this.destroyed) return;
      this._emit("reconnecting", "Buffering...");
    }

    _handleVideoError() {
      if (this.destroyed || this.protocol !== "hls") return;
      this._scheduleReconnect("Gagal memuat video HLS");
    }

    _scheduleReconnect(detail) {
      if (this.destroyed) return;
      this._clearTimers();
      this._teardownTransport();

      if (!this.autoReconnect) {
        this._emit("offline", detail);
        return;
      }

      const idx = Math.min(this.retryCount, BACKOFF_STEPS_MS.length - 1);
      const delay = BACKOFF_STEPS_MS[idx];
      this.retryCount += 1;

      if (this.retryCount >= 3) {
        this._emit("offline", `${detail} (coba ulang ${Math.round(delay / 1000)}d)`);
      } else {
        this._emit("reconnecting", `${detail} (coba ulang ${Math.round(delay / 1000)}d)`);
      }

      this.reconnectTimer = setTimeout(() => {
        if (this.destroyed) return;
        // On retry, alternate back to WebRTC if auto mode so recovered cameras get low latency.
        if (this.preferMode === "auto" && this.retryCount % 2 === 0) {
          this.protocol = "webrtc";
        }
        this._connect(true);
      }, delay);
    }
  }

  window.RustEyeStreamPlayer = RustEyeStreamPlayer;
})();
