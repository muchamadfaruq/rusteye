window.rustEyeApp = function () {
  return {
    // Auth
    authChecked: false,
    authenticated: false,
    showLoginModal: false,
    loginPassword: "",
    loginError: "",
    loginLoading: false,

    // Navigation & Layout
    activeTab: "live",
    gridMode: localStorage.getItem("rusteye_grid") || "2x2",
    selectedGroup: "all",
    preferMode: localStorage.getItem("rusteye_mode") || "auto",
    autoReconnect: localStorage.getItem("rusteye_autoreconnect") !== "false",

    // Data
    cameras: [],
    presets: [],
    cameraStates: {},
    probeResults: {},
    probingCameraId: null,
    serverInfo: null,
    syncingRelay: false,

    // Recordings & Storage Quota
    storageSummaries: [],
    selectedRecCameraId: "",
    recordings: [],
    loadingRecordings: false,
    activeRecording: null,
    cleaningRecordings: false,
    recFilterFrom: "",
    recFilterTo: "",

    // Face Detection & History
    faceEvents: [],
    faceStats: null,
    selectedFaceCameraId: "",
    loadingFaces: false,
    loadingMoreFaces: false,
    hasMoreFaces: false,
    scanningFaceCameraId: null,
    activeFaceEvent: null,
    _facePollTimer: null,

    // License Plate (ALPR) History
    plateEvents: [],
    plateStats: null,
    selectedPlateCameraId: "",
    plateSearchQuery: "",
    loadingPlates: false,
    loadingMorePlates: false,
    hasMorePlates: false,
    scanningPlateCameraId: null,
    activePlateEvent: null,

    // Live players registry (not reactive Proxy issues)
    _gridPlayers: {},
    _focusPlayer: null,
    _tapTracker: {},
    _touchStartX: 0,

    // Focus / Fullscreen Modal
    focusCamera: null,
    focusProfile: "main",
    focusMuted: true,
    focusState: { status: "connecting", protocol: "webrtc", profile: "main", detail: "" },
    capturingSnapshot: false,

    // Camera Form Sheet / Modal
    showCameraForm: false,
    editingCameraId: null,
    savingCamera: false,
    testingUrl: false,
    formProbeResult: null,
    cameraForm: {
      name: "",
      group_name: "Rumah",
      brand: "ezviz",
      main_stream_url: "",
      sub_stream_url: "",
      clear_sub_stream: false,
      enabled: true,
      is_public: false,
      record_enabled: false,
      record_max_mb: 1024,
      face_detect_enabled: false,
      face_detect_interval_secs: 3,
      face_detect_cooldown_secs: 15,
      face_max_events: 200,
      plate_detect_enabled: false,
      plate_detect_interval_secs: 3,
      plate_detect_cooldown_secs: 20,
      plate_max_events: 200,
    },
    helperForm: {
      host: "",
      port: 554,
      username: "admin",
      password: "",
      channel: 1,
      custom_main_path: "/stream1",
      custom_sub_path: "/stream2",
    },

    // Delete Modal
    deleteTarget: null,
    deletingCamera: false,

    // PWA Install
    installPromptEvent: null,

    // Toasts
    toasts: [],
    _toastSeq: 0,

    async init() {
      this._registerServiceWorker();
      window.addEventListener("beforeinstallprompt", (e) => {
        e.preventDefault();
        this.installPromptEvent = e;
      });
      window.addEventListener("keydown", (e) => {
        if (e.key === "Escape") {
          if (this.focusCamera) this.closeFocus();
          else if (this.activeFaceEvent) this.activeFaceEvent = null;
          else if (this.showLoginModal) this.showLoginModal = false;
          else if (this.showCameraForm) this.closeCameraForm();
          else if (this.deleteTarget) this.deleteTarget = null;
        } else if (this.focusCamera && e.key === "ArrowRight") {
          this.stepFocusCamera(1);
        } else if (this.focusCamera && e.key === "ArrowLeft") {
          this.stepFocusCamera(-1);
        }
      });

      window.addEventListener("hashchange", () => {
        if (!this.authenticated) return;
        const hashTab = window.location.hash.replace(/^#/, "");
        if (["live", "cameras", "recordings", "faces", "plates", "settings"].includes(hashTab) && hashTab !== this.activeTab) {
          this.switchTab(hashTab);
        }
      });

      this.$watch("gridMode", (val) => localStorage.setItem("rusteye_grid", val));
      this.$watch("preferMode", (val) => {
        localStorage.setItem("rusteye_mode", val);
        Object.values(this._gridPlayers).forEach((p) => p.setPreferMode(val));
        if (this._focusPlayer) this._focusPlayer.setPreferMode(val);
      });
      this.$watch("autoReconnect", (val) => {
        localStorage.setItem("rusteye_autoreconnect", String(val));
        Object.values(this._gridPlayers).forEach((p) => p.setAutoReconnect(val));
        if (this._focusPlayer) this._focusPlayer.setAutoReconnect(val);
      });

      await this.checkAuth();
    },

    _registerServiceWorker() {
      if ("serviceWorker" in navigator) {
        navigator.serviceWorker.register("/sw.js").catch(() => {});
      }
    },

    showToast(message, type = "info") {
      const id = ++this._toastSeq;
      this.toasts.push({ id, message, type });
      setTimeout(() => {
        this.toasts = this.toasts.filter((t) => t.id !== id);
      }, 3600);
    },

    async apiFetch(url, options = {}) {
      const resp = await fetch(url, {
        credentials: "same-origin",
        ...options,
      });
      if (resp.status === 401 && url !== "/api/auth/login" && url !== "/api/auth/me") {
        this.authenticated = false;
        this.destroyAllGridPlayers();
        this.closeFocus();
        throw new Error("Sesi berakhir, silakan login ulang");
      }
      return resp;
    },

    async checkAuth() {
      try {
        const resp = await fetch("/api/auth/me", { credentials: "same-origin" });
        const data = await resp.json();
        this.authenticated = Boolean(data.authenticated);
        if (this.authenticated) {
          await this.loadInitialData();
        } else {
          await this.loadPublicView();
        }
      } catch (_) {
        this.authenticated = false;
        await this.loadPublicView();
      } finally {
        this.authChecked = true;
      }
    },

    _resolveInitialTab() {
      const valid = ["live", "cameras", "recordings", "faces", "plates", "settings"];
      const hashTab = window.location.hash.replace(/^#/, "");
      if (valid.includes(hashTab)) return hashTab;
      const savedTab = localStorage.getItem("rusteye_tab");
      if (valid.includes(savedTab)) return savedTab;
      return "live";
    },

    async loadPublicView() {
      this.activeTab = "live";
      if (window.location.hash) {
        window.history.replaceState(null, "", window.location.pathname);
      }
      this.destroyAllGridPlayers();
      await this.fetchPublicCameras();
      this.$nextTick(() => this.syncGridPlayers());
    },

    async fetchPublicCameras() {
      try {
        const resp = await fetch("/api/public/cameras", { credentials: "same-origin" });
        if (!resp.ok) {
          this.cameras = [];
          return;
        }
        this.cameras = await resp.json();
        if (this.selectedGroup !== "all" && !this.groups.includes(this.selectedGroup)) {
          this.selectedGroup = "all";
        }
      } catch (_) {
        this.cameras = [];
      }
    },

    openLoginModal() {
      this.loginError = "";
      this.loginPassword = "";
      this.showLoginModal = true;
      this.$nextTick(() => {
        const el = document.getElementById("admin-password");
        if (el) el.focus();
      });
    },

    async login() {
      if (!this.loginPassword.trim()) {
        this.loginError = "Masukkan password admin terlebih dahulu.";
        return;
      }
      this.loginLoading = true;
      this.loginError = "";
      try {
        const resp = await fetch("/api/auth/login", {
          method: "POST",
          credentials: "same-origin",
          headers: { "Content-Type": "application/json" },
          body: JSON.stringify({ password: this.loginPassword }),
        });
        const data = await resp.json().catch(() => ({}));
        if (!resp.ok) {
          this.loginError = data.error || "Login gagal";
          return;
        }
        this.loginPassword = "";
        this.showLoginModal = false;
        this.authenticated = true;
        this.destroyAllGridPlayers();
        this.showToast("Berhasil masuk sebagai Admin", "success");
        await this.loadInitialData();
      } catch (_) {
        this.loginError = "Tidak dapat terhubung ke server RustEye.";
      } finally {
        this.loginLoading = false;
      }
    },

    async logout() {
      this.stopFacePolling();
      try {
        await fetch("/api/auth/logout", { method: "POST", credentials: "same-origin" });
      } catch (_) {}
      this.destroyAllGridPlayers();
      this.closeFocus();
      this.authenticated = false;
      this.serverInfo = null;
      this.activeTab = "live";
      this.showToast("Keluar dari mode Admin — kembali ke tampilan publik", "info");
      await this.loadPublicView();
    },

    async loadInitialData() {
      await Promise.all([this.fetchPresets(), this.fetchCameras(), this.fetchServerInfo()]);
      const targetTab = this._resolveInitialTab();
      this.switchTab(targetTab);
    },

    async fetchPresets() {
      try {
        const resp = await this.apiFetch("/api/presets");
        if (resp.ok) {
          this.presets = await resp.json();
        }
      } catch (_) {}
    },

    async fetchCameras() {
      try {
        const resp = await this.apiFetch("/api/cameras");
        if (!resp.ok) return;
        const list = await resp.json();
        this.cameras = list;
        if (this.selectedGroup !== "all" && !this.groups.includes(this.selectedGroup)) {
          this.selectedGroup = "all";
        }
      } catch (err) {
        this.showToast(err.message || "Gagal memuat kamera", "error");
      }
    },

    async fetchServerInfo() {
      try {
        const resp = await this.apiFetch("/api/settings/info");
        if (resp.ok) {
          this.serverInfo = await resp.json();
        }
      } catch (_) {}
    },

    get groups() {
      const set = new Set(this.cameras.map((c) => c.group_name || "Umum"));
      return Array.from(set).sort((a, b) => a.localeCompare(b));
    },

    get activeLiveCameras() {
      return this.cameras.filter((c) => {
        if (!c.enabled) return false;
        if (this.selectedGroup === "all") return true;
        return (c.group_name || "Umum") === this.selectedGroup;
      });
    },

    get gridClass() {
      if (this.gridMode === "1x1") return "grid-cols-1 max-w-4xl mx-auto";
      if (this.gridMode === "3x3") return "grid-cols-1 sm:grid-cols-2 lg:grid-cols-3";
      return "grid-cols-1 sm:grid-cols-2";
    },

    get currentPresetMeta() {
      return this.presets.find((p) => p.id === this.cameraForm.brand) || this.presets[0] || null;
    },

    get liveCount() {
      return this.activeLiveCameras.filter((c) => this.cameraState(c.id).status === "live").length;
    },

    cameraState(id) {
      return (
        this.cameraStates[id] || {
          status: "connecting",
          protocol: this.preferMode === "hls" ? "hls" : "webrtc",
          profile: "sub",
          detail: "",
        }
      );
    },

    statusLabel(status) {
      if (status === "live") return "Live";
      if (status === "reconnecting") return "Reconnecting";
      if (status === "offline") return "Offline";
      return "Memuat...";
    },

    statusDotClass(status) {
      if (status === "live") return "bg-emerald-400 shadow-[0_0_8px_rgba(52,211,153,0.85)]";
      if (status === "reconnecting" || status === "connecting") return "bg-amber-400 animate-pulse";
      return "bg-rose-500";
    },

    statusBadgeClass(status) {
      if (status === "live") return "bg-emerald-500/20 text-emerald-300 border-emerald-400/30";
      if (status === "reconnecting" || status === "connecting") {
        return "bg-amber-500/20 text-amber-200 border-amber-400/30";
      }
      return "bg-rose-500/20 text-rose-200 border-rose-400/30";
    },

    switchTab(tab) {
      const valid = ["live", "cameras", "recordings", "faces", "plates", "settings"];
      if (!valid.includes(tab)) {
        tab = "live";
      }
      this.activeTab = tab;
      if (this.authenticated) {
        localStorage.setItem("rusteye_tab", tab);
        if (window.location.hash !== `#${tab}`) {
          window.history.replaceState(null, "", `#${tab}`);
        }
      }
      if (tab !== "faces") {
        this.stopFacePolling();
      }
      if (tab === "live") {
        this.$nextTick(() => this.syncGridPlayers());
      } else {
        this.destroyAllGridPlayers();
        if (tab === "settings") {
          this.fetchServerInfo();
        } else if (tab === "recordings") {
          this.loadRecordingsTab();
        } else if (tab === "faces") {
          this.loadFacesTab();
          this.startFacePolling();
        } else if (tab === "plates") {
          this.loadPlatesTab();
        }
      }
    },

    selectGroup(group) {
      this.selectedGroup = group;
      this.$nextTick(() => this.syncGridPlayers());
    },

    syncGridPlayers() {
      if (this.activeTab !== "live") return;
      const desiredIds = new Set(this.activeLiveCameras.map((c) => c.id));

      // Destroy players no longer visible
      Object.keys(this._gridPlayers).forEach((id) => {
        if (!desiredIds.has(id)) {
          this._gridPlayers[id].destroy();
          delete this._gridPlayers[id];
        }
      });

      // Create missing players
      this.activeLiveCameras.forEach((cam) => {
        if (this._gridPlayers[cam.id]) return;
        const videoEl = document.getElementById(`video-grid-${cam.id}`);
        if (!videoEl) return;

        const player = new window.RustEyeStreamPlayer(videoEl, cam, {
          profile: "sub",
          preferMode: this.preferMode,
          autoReconnect: this.autoReconnect,
          onStateChange: (state) => {
            this.cameraStates = { ...this.cameraStates, [cam.id]: state };
          },
        });
        this._gridPlayers[cam.id] = player;
        player.start();
      });
    },

    destroyAllGridPlayers() {
      Object.values(this._gridPlayers).forEach((p) => p.destroy());
      this._gridPlayers = {};
    },

    reconnectGridCamera(id) {
      const player = this._gridPlayers[id];
      if (player) {
        player.reconnect();
        this.showToast("Menghubungkan ulang kamera...", "info");
      }
    },

    handleCardTap(cam) {
      // Single tap opens focus/HD view immediately for smooth mobile UX; double-tap also works safely.
      this.openFocus(cam);
    },

    openFocus(cam) {
      this.destroyFocusPlayer();
      this.focusCamera = cam;
      this.focusProfile = "main";
      this.focusMuted = true;
      this.focusState = {
        status: "connecting",
        protocol: this.preferMode === "hls" ? "hls" : "webrtc",
        profile: "main",
        detail: "",
      };

      this.$nextTick(() => {
        const videoEl = document.getElementById("video-focus-player");
        if (!videoEl) return;
        videoEl.muted = this.focusMuted;
        const player = new window.RustEyeStreamPlayer(videoEl, cam, {
          profile: this.focusProfile,
          preferMode: this.preferMode,
          autoReconnect: this.autoReconnect,
          onStateChange: (state) => {
            this.focusState = state;
          },
        });
        this._focusPlayer = player;
        player.start();
      });
    },

    closeFocus() {
      this.destroyFocusPlayer();
      this.focusCamera = null;
      if (document.fullscreenElement) {
        document.exitFullscreen().catch(() => {});
      }
    },

    destroyFocusPlayer() {
      if (this._focusPlayer) {
        this._focusPlayer.destroy();
        this._focusPlayer = null;
      }
    },

    toggleFocusProfile() {
      if (!this.focusCamera || !this.focusCamera.has_sub_stream) return;
      this.focusProfile = this.focusProfile === "main" ? "sub" : "main";
      if (this._focusPlayer) {
        this._focusPlayer.switchProfile(this.focusProfile);
      }
    },

    toggleFocusMute() {
      this.focusMuted = !this.focusMuted;
      const videoEl = document.getElementById("video-focus-player");
      if (videoEl) {
        videoEl.muted = this.focusMuted;
      }
    },

    reconnectFocus() {
      if (this._focusPlayer) {
        this._focusPlayer.reconnect();
      }
    },

    stepFocusCamera(delta) {
      if (!this.focusCamera) return;
      const list = this.activeLiveCameras;
      if (list.length <= 1) return;
      const idx = list.findIndex((c) => c.id === this.focusCamera.id);
      if (idx === -1) return;
      const nextIdx = (idx + delta + list.length) % list.length;
      this.openFocus(list[nextIdx]);
    },

    onFocusTouchStart(event) {
      this._touchStartX = event.changedTouches[0].clientX;
    },

    onFocusTouchEnd(event) {
      const dx = event.changedTouches[0].clientX - this._touchStartX;
      if (Math.abs(dx) > 55) {
        this.stepFocusCamera(dx < 0 ? 1 : -1);
      }
    },

    toggleBrowserFullscreen() {
      const el = document.getElementById("focus-stage");
      if (!el) return;
      if (document.fullscreenElement) {
        document.exitFullscreen().catch(() => {});
      } else if (el.requestFullscreen) {
        el.requestFullscreen().catch(() => {});
      }
    },

    async captureSnapshot(cam, useFocusPlayer = false) {
      if (this.capturingSnapshot) return;
      this.capturingSnapshot = true;
      try {
        const player = useFocusPlayer ? this._focusPlayer : this._gridPlayers[cam.id];
        let blob;
        if (player) {
          blob = await player.captureFrameBlob();
        } else {
          const snapUrl = cam.snapshot_url || `/api/cameras/${encodeURIComponent(cam.id)}/snapshot?profile=main`;
          const resp = await this.apiFetch(snapUrl);
          if (!resp.ok) throw new Error("Gagal mengambil snapshot");
          blob = await resp.blob();
        }
        const url = URL.createObjectURL(blob);
        const a = document.createElement("a");
        const safeName = cam.name.toLowerCase().replace(/[^a-z0-9]+/g, "-").replace(/^-|-$/g, "") || "cam";
        const ts = new Date().toISOString().replace(/[:.]/g, "-").slice(0, 19);
        a.href = url;
        a.download = `rusteye-${safeName}-${ts}.jpg`;
        document.body.appendChild(a);
        a.click();
        a.remove();
        setTimeout(() => URL.revokeObjectURL(url), 1000);
        this.showToast(`Snapshot "${cam.name}" berhasil disimpan`, "success");
      } catch (err) {
        this.showToast(err.message || "Gagal mengambil snapshot", "error");
      } finally {
        this.capturingSnapshot = false;
      }
    },

    // Camera Form & Preset Helper
    openAddCamera() {
      this.editingCameraId = null;
      this.formProbeResult = null;
      this.cameraForm = {
        name: "",
        group_name: this.selectedGroup !== "all" ? this.selectedGroup : "Rumah",
        brand: "ezviz",
        main_stream_url: "",
        sub_stream_url: "",
        clear_sub_stream: false,
        enabled: true,
        is_public: false,
        record_enabled: false,
        record_max_mb: 1024,
        face_detect_enabled: false,
        face_detect_interval_secs: 3,
        face_detect_cooldown_secs: 15,
        face_max_events: 200,
        plate_detect_enabled: false,
        plate_detect_interval_secs: 3,
        plate_detect_cooldown_secs: 20,
        plate_max_events: 200,
      };
      this.helperForm = {
        host: "",
        port: 554,
        username: "admin",
        password: "",
        channel: 1,
        custom_main_path: "/stream1",
        custom_sub_path: "/stream2",
      };
      this.showCameraForm = true;
    },

    _parseMaskedRtsp(maskedUrl) {
      if (!maskedUrl) return null;
      try {
        const normalized = maskedUrl.replace(/^rtsp(s?):\/\//i, "http$1://");
        const u = new URL(normalized);
        const pathWithQuery = `${u.pathname || ""}${u.search || ""}`;
        let channel = 1;
        const chEzviz = pathWithQuery.match(/\/ch(\d+)\//i);
        const chHik = pathWithQuery.match(/\/Streaming\/Channels\/(\d+)0[12]/i);
        const chDahua = pathWithQuery.match(/[?&]channel=(\d+)/i);
        if (chEzviz) channel = Number(chEzviz[1]) || 1;
        else if (chHik) channel = Number(chHik[1]) || 1;
        else if (chDahua) channel = Number(chDahua[1]) || 1;

        return {
          host: u.hostname || "",
          port: u.port ? Number(u.port) : 554,
          username: u.username ? decodeURIComponent(u.username) : "",
          channel,
          path: pathWithQuery || "/stream1",
        };
      } catch (_) {
        return null;
      }
    },

    openEditCamera(cam) {
      this.editingCameraId = cam.id;
      this.formProbeResult = null;
      const meta = this.presets.find((p) => p.id === cam.brand);
      const parsedMain = this._parseMaskedRtsp(cam.main_stream_masked);
      const parsedSub = this._parseMaskedRtsp(cam.sub_stream_masked);

      this.cameraForm = {
        name: cam.name,
        group_name: cam.group_name,
        brand: cam.brand,
        main_stream_url: "",
        sub_stream_url: "",
        clear_sub_stream: false,
        enabled: cam.enabled,
        is_public: Boolean(cam.is_public),
        record_enabled: Boolean(cam.record_enabled),
        record_max_mb: Number(cam.record_max_mb) || 1024,
        face_detect_enabled: Boolean(cam.face_detect_enabled),
        face_detect_interval_secs: Number(cam.face_detect_interval_secs) || 3,
        face_detect_cooldown_secs: Number(cam.face_detect_cooldown_secs) || 15,
        face_max_events: Number(cam.face_max_events) || 200,
        plate_detect_enabled: Boolean(cam.plate_detect_enabled),
        plate_detect_interval_secs: Number(cam.plate_detect_interval_secs) || 3,
        plate_detect_cooldown_secs: Number(cam.plate_detect_cooldown_secs) || 20,
        plate_max_events: Number(cam.plate_max_events) || 200,
      };
      this.helperForm = {
        host: parsedMain ? parsedMain.host : "",
        port: parsedMain ? parsedMain.port : (meta ? meta.default_port : 554),
        username: parsedMain && parsedMain.username ? parsedMain.username : (meta ? meta.default_username : "admin"),
        password: "",
        channel: parsedMain ? parsedMain.channel : 1,
        custom_main_path: parsedMain ? parsedMain.path : "/stream1",
        custom_sub_path: parsedSub ? parsedSub.path : "/stream2",
      };
      this.showCameraForm = true;
    },

    closeCameraForm() {
      this.showCameraForm = false;
      this.formProbeResult = null;
    },

    onBrandChange() {
      const meta = this.currentPresetMeta;
      if (!meta) return;
      this.helperForm.port = meta.default_port || 554;
      this.helperForm.username = meta.default_username;
    },

    async generatePresetUrls() {
      if (!this.helperForm.host.trim()) {
        this.showToast("Isi alamat IP kamera terlebih dahulu", "error");
        return;
      }
      try {
        const resp = await this.apiFetch("/api/presets/build-url", {
          method: "POST",
          headers: { "Content-Type": "application/json" },
          body: JSON.stringify({
            brand: this.cameraForm.brand,
            host: this.helperForm.host.trim(),
            port: Number(this.helperForm.port) || 554,
            username: this.helperForm.username.trim() || null,
            password: this.helperForm.password || null,
            channel: Number(this.helperForm.channel) || 1,
            custom_main_path: this.helperForm.custom_main_path.trim() || null,
            custom_sub_path: this.helperForm.custom_sub_path.trim() || null,
          }),
        });
        const data = await resp.json().catch(() => ({}));
        if (!resp.ok) {
          this.showToast(data.error || "Gagal merakit URL RTSP", "error");
          return;
        }
        this.cameraForm.main_stream_url = data.main_stream_url;
        this.cameraForm.sub_stream_url = data.sub_stream_url || "";
        this.cameraForm.clear_sub_stream = false;
        this.showToast("URL RTSP Main & Sub berhasil dirakit", "success");
      } catch (err) {
        this.showToast(err.message || "Gagal merakit URL RTSP", "error");
      }
    },

    async testFormUrl() {
      const url = this.cameraForm.main_stream_url.trim();
      if (!url) {
        this.showToast("Masukkan atau rakit URL RTSP Main Stream terlebih dahulu", "error");
        return;
      }
      this.testingUrl = true;
      this.formProbeResult = null;
      try {
        const resp = await this.apiFetch("/api/cameras/probe-url", {
          method: "POST",
          headers: { "Content-Type": "application/json" },
          body: JSON.stringify({ rtsp_url: url }),
        });
        const data = await resp.json().catch(() => ({}));
        if (!resp.ok) {
          this.showToast(data.error || "Tes koneksi gagal", "error");
          return;
        }
        this.formProbeResult = data;
        this.showToast(
          data.online ? "Kamera ONLINE dan merespons!" : data.error || "Kamera offline",
          data.online ? "success" : "error"
        );
      } catch (err) {
        this.showToast(err.message || "Tes koneksi gagal", "error");
      } finally {
        this.testingUrl = false;
      }
    },

    async saveCamera() {
      if (!this.cameraForm.name.trim()) {
        this.showToast("Nama kamera wajib diisi", "error");
        return;
      }
      if (!this.editingCameraId && !this.cameraForm.main_stream_url.trim()) {
        this.showToast("URL RTSP Main Stream wajib diisi", "error");
        return;
      }

      this.savingCamera = true;
      try {
        const isEdit = Boolean(this.editingCameraId);
        const url = isEdit
          ? `/api/cameras/${encodeURIComponent(this.editingCameraId)}`
          : "/api/cameras";
        const method = isEdit ? "PUT" : "POST";
        const payload = isEdit
          ? {
              name: this.cameraForm.name.trim(),
              group_name: this.cameraForm.group_name.trim() || "Umum",
              brand: this.cameraForm.brand,
              main_stream_url: this.cameraForm.main_stream_url.trim() || null,
              sub_stream_url: this.cameraForm.sub_stream_url.trim() || null,
              clear_sub_stream: this.cameraForm.clear_sub_stream,
              enabled: this.cameraForm.enabled,
              is_public: this.cameraForm.is_public,
              record_enabled: this.cameraForm.record_enabled,
              record_max_mb: Math.max(50, Number(this.cameraForm.record_max_mb) || 1024),
              face_detect_enabled: this.cameraForm.face_detect_enabled,
              face_detect_interval_secs: Math.min(60, Math.max(2, Number(this.cameraForm.face_detect_interval_secs) || 3)),
              face_detect_cooldown_secs: Math.min(300, Math.max(3, Number(this.cameraForm.face_detect_cooldown_secs) || 15)),
              face_max_events: Math.min(5000, Math.max(10, Number(this.cameraForm.face_max_events) || 200)),
              plate_detect_enabled: this.cameraForm.plate_detect_enabled,
              plate_detect_interval_secs: Math.min(60, Math.max(2, Number(this.cameraForm.plate_detect_interval_secs) || 3)),
              plate_detect_cooldown_secs: Math.min(300, Math.max(3, Number(this.cameraForm.plate_detect_cooldown_secs) || 20)),
              plate_max_events: Math.min(5000, Math.max(10, Number(this.cameraForm.plate_max_events) || 200)),
            }
          : {
              name: this.cameraForm.name.trim(),
              group_name: this.cameraForm.group_name.trim() || "Umum",
              brand: this.cameraForm.brand,
              main_stream_url: this.cameraForm.main_stream_url.trim(),
              sub_stream_url: this.cameraForm.sub_stream_url.trim() || null,
              enabled: this.cameraForm.enabled,
              is_public: this.cameraForm.is_public,
              record_enabled: this.cameraForm.record_enabled,
              record_max_mb: Math.max(50, Number(this.cameraForm.record_max_mb) || 1024),
              face_detect_enabled: this.cameraForm.face_detect_enabled,
              face_detect_interval_secs: Math.min(60, Math.max(2, Number(this.cameraForm.face_detect_interval_secs) || 3)),
              face_detect_cooldown_secs: Math.min(300, Math.max(3, Number(this.cameraForm.face_detect_cooldown_secs) || 15)),
              face_max_events: Math.min(5000, Math.max(10, Number(this.cameraForm.face_max_events) || 200)),
              plate_detect_enabled: this.cameraForm.plate_detect_enabled,
              plate_detect_interval_secs: Math.min(60, Math.max(2, Number(this.cameraForm.plate_detect_interval_secs) || 3)),
              plate_detect_cooldown_secs: Math.min(300, Math.max(3, Number(this.cameraForm.plate_detect_cooldown_secs) || 20)),
              plate_max_events: Math.min(5000, Math.max(10, Number(this.cameraForm.plate_max_events) || 200)),
            };

        const resp = await this.apiFetch(url, {
          method,
          headers: { "Content-Type": "application/json" },
          body: JSON.stringify(payload),
        });
        const data = await resp.json().catch(() => ({}));
        if (!resp.ok) {
          this.showToast(data.error || "Gagal menyimpan kamera", "error");
          return;
        }

        if (data.relay_warning) {
          this.showToast(data.relay_warning, "warning");
        } else {
          this.showToast(isEdit ? "Kamera berhasil diperbarui" : "Kamera berhasil ditambahkan", "success");
        }

        this.closeCameraForm();
        await this.fetchCameras();
        if (this.activeTab === "live") {
          this.destroyAllGridPlayers();
          this.$nextTick(() => this.syncGridPlayers());
        }
      } catch (err) {
        this.showToast(err.message || "Gagal menyimpan kamera", "error");
      } finally {
        this.savingCamera = false;
      }
    },

    async probeCamera(cam) {
      this.probingCameraId = cam.id;
      try {
        const resp = await this.apiFetch(`/api/cameras/${encodeURIComponent(cam.id)}/probe?profile=main`, {
          method: "POST",
        });
        const data = await resp.json().catch(() => ({}));
        if (!resp.ok) {
          this.showToast(data.error || "Tes koneksi gagal", "error");
          return;
        }
        this.probeResults = { ...this.probeResults, [cam.id]: data };
        if (data.online) {
          const res = data.width && data.height ? `${data.width}x${data.height}` : "OK";
          this.showToast(`${cam.name}: ONLINE (${res}, ${data.video_codec || "?"})`, "success");
        } else {
          this.showToast(`${cam.name}: ${data.error || "Offline"}`, "error");
        }
      } catch (err) {
        this.showToast(err.message || "Tes koneksi gagal", "error");
      } finally {
        this.probingCameraId = null;
      }
    },

    async toggleCameraEnabled(cam) {
      try {
        const resp = await this.apiFetch(`/api/cameras/${encodeURIComponent(cam.id)}`, {
          method: "PUT",
          headers: { "Content-Type": "application/json" },
          body: JSON.stringify({ enabled: !cam.enabled }),
        });
        if (!resp.ok) {
          const data = await resp.json().catch(() => ({}));
          this.showToast(data.error || "Gagal mengubah status kamera", "error");
          return;
        }
        await this.fetchCameras();
        this.showToast(
          !cam.enabled ? `"${cam.name}" diaktifkan` : `"${cam.name}" dinonaktifkan`,
          "info"
        );
      } catch (err) {
        this.showToast(err.message || "Gagal mengubah status kamera", "error");
      }
    },

    async toggleCameraPublic(cam) {
      try {
        const nextPublic = !cam.is_public;
        const resp = await this.apiFetch(`/api/cameras/${encodeURIComponent(cam.id)}`, {
          method: "PUT",
          headers: { "Content-Type": "application/json" },
          body: JSON.stringify({ is_public: nextPublic }),
        });
        if (!resp.ok) {
          const data = await resp.json().catch(() => ({}));
          this.showToast(data.error || "Gagal mengubah akses publik kamera", "error");
          return;
        }
        await this.fetchCameras();
        this.showToast(
          nextPublic
            ? `"${cam.name}" sekarang tampil di halaman publik tanpa login`
            : `"${cam.name}" diubah menjadi privat (khusus admin)`,
          nextPublic ? "success" : "info"
        );
      } catch (err) {
        this.showToast(err.message || "Gagal mengubah akses publik kamera", "error");
      }
    },

    async confirmDeleteCamera() {
      if (!this.deleteTarget) return;
      this.deletingCamera = true;
      try {
        const cam = this.deleteTarget;
        const resp = await this.apiFetch(`/api/cameras/${encodeURIComponent(cam.id)}`, {
          method: "DELETE",
        });
        if (!resp.ok && resp.status !== 204) {
          const data = await resp.json().catch(() => ({}));
          this.showToast(data.error || "Gagal menghapus kamera", "error");
          return;
        }
        if (this._gridPlayers[cam.id]) {
          this._gridPlayers[cam.id].destroy();
          delete this._gridPlayers[cam.id];
        }
        this.deleteTarget = null;
        await this.fetchCameras();
        this.showToast(`Kamera "${cam.name}" dihapus`, "success");
      } catch (err) {
        this.showToast(err.message || "Gagal menghapus kamera", "error");
      } finally {
        this.deletingCamera = false;
      }
    },

    async syncRelay() {
      this.syncingRelay = true;
      try {
        const resp = await this.apiFetch("/api/cameras/sync", { method: "POST" });
        const data = await resp.json().catch(() => ({}));
        if (!resp.ok) {
          this.showToast(data.error || "Gagal sinkronisasi ke MediaMTX", "error");
          return;
        }
        await this.fetchServerInfo();
        if (data.errors && data.errors.length > 0) {
          this.showToast(`Sinkron sebagian: ${data.synced} ok, ${data.errors.length} gagal`, "warning");
        } else {
          this.showToast(`Sinkronisasi selesai (${data.synced} kamera aktif)`, "success");
        }
      } catch (err) {
        this.showToast(err.message || "Gagal sinkronisasi ke MediaMTX", "error");
      } finally {
        this.syncingRelay = false;
      }
    },

    async loadRecordingsTab() {
      await this.fetchStorageSummaries();
      if (!this.selectedRecCameraId && this.cameras.length > 0) {
        const recCam = this.cameras.find((c) => c.record_enabled) || this.cameras[0];
        this.selectedRecCameraId = recCam.id;
      }
      if (this.selectedRecCameraId) {
        await this.fetchCameraRecordings(this.selectedRecCameraId);
      }
    },

    async fetchStorageSummaries() {
      try {
        const resp = await this.apiFetch("/api/recordings/summary");
        if (resp.ok) {
          this.storageSummaries = await resp.json();
        }
      } catch (_) {}
    },

    async selectRecordingCamera(cameraId) {
      this.selectedRecCameraId = cameraId;
      this.activeRecording = null;
      await this.fetchCameraRecordings(cameraId);
    },

    async fetchCameraRecordings(cameraId) {
      if (!cameraId) {
        this.recordings = [];
        return;
      }
      this.loadingRecordings = true;
      try {
        const params = new URLSearchParams();
        if (this.recFilterFrom) {
          const d = new Date(this.recFilterFrom);
          if (!Number.isNaN(d.getTime())) params.set("from", d.toISOString());
        }
        if (this.recFilterTo) {
          const d = new Date(this.recFilterTo);
          if (!Number.isNaN(d.getTime())) params.set("to", d.toISOString());
        }
        const qs = params.toString();
        const url = `/api/recordings/${encodeURIComponent(cameraId)}${qs ? `?${qs}` : ""}`;
        const resp = await this.apiFetch(url);
        if (resp.ok) {
          this.recordings = await resp.json();
        } else {
          this.recordings = [];
        }
      } catch (_) {
        this.recordings = [];
      } finally {
        this.loadingRecordings = false;
      }
    },

    async resetRecordingFilter() {
      this.recFilterFrom = "";
      this.recFilterTo = "";
      if (this.selectedRecCameraId) {
        await this.fetchCameraRecordings(this.selectedRecCameraId);
      }
    },

    formatDuration(secs) {
      const s = Math.max(0, Math.round(Number(secs) || 0));
      if (s < 60) return `${s} dtk`;
      const m = Math.floor(s / 60);
      const rem = s % 60;
      return rem > 0 ? `${m} mnt ${rem} dtk` : `${m} mnt`;
    },

    playRecording(seg, seekSecs = 0) {
      this.activeRecording = seg;
      this.$nextTick(() => {
        const vid = document.getElementById("recording-player");
        if (!vid) return;
        const targetTime = Math.max(0, Number(seekSecs) || 0);
        const startPlayback = () => {
          if (targetTime > 0 && Number.isFinite(vid.duration)) {
            vid.currentTime = Math.min(targetTime, Math.max(0, vid.duration - 0.5));
          } else if (targetTime > 0) {
            vid.currentTime = targetTime;
          }
          vid.play().catch(() => {});
        };
        vid.onloadedmetadata = () => {
          vid.onloadedmetadata = null;
          startPlayback();
        };
        vid.load();
      });
    },

    hasAdjacentRecording(step) {
      if (!this.activeRecording || !this.recordings.length) return false;
      const idx = this.recordings.findIndex((r) => r.filename === this.activeRecording.filename);
      if (idx === -1) return false;
      const nextIdx = idx + step;
      return nextIdx >= 0 && nextIdx < this.recordings.length;
    },

    playAdjacentRecording(step) {
      if (!this.hasAdjacentRecording(step)) return;
      const idx = this.recordings.findIndex((r) => r.filename === this.activeRecording.filename);
      this.playRecording(this.recordings[idx + step], 0);
    },

    async jumpToFaceEventRecording(ev) {
      if (!ev) return;
      try {
        const qs = new URLSearchParams({ timestamp: ev.detected_at }).toString();
        const resp = await this.apiFetch(
          `/api/recordings/locate/${encodeURIComponent(ev.camera_id)}?${qs}`
        );
        const data = await resp.json().catch(() => ({}));
        if (!resp.ok) {
          this.showToast(
            data.error || "Rekaman video untuk waktu kejadian ini tidak ditemukan",
            "error"
          );
          return;
        }
        this.activeFaceEvent = null;
        this.activePlateEvent = null;
        this.activeTab = "recordings";
        localStorage.setItem("rusteye_active_tab", "recordings");
        this.selectedRecCameraId = ev.camera_id;
        this.recFilterFrom = "";
        this.recFilterTo = "";
        await Promise.all([
          this.fetchStorageSummaries(),
          this.fetchCameraRecordings(ev.camera_id),
        ]);
        this.playRecording(data.segment, data.preroll_secs);
        this.showToast(
          `Melompat ke detik ke-${Math.round(data.preroll_secs)} (5 dtk sebelum kejadian)`,
          "success"
        );
      } catch (err) {
        this.showToast(err.message || "Gagal mencari rekaman kejadian", "error");
      }
    },

    exportCurrentClip() {
      if (!this.activeRecording) return;
      const vid = document.getElementById("recording-player");
      const current = vid && Number.isFinite(vid.currentTime) ? vid.currentTime : 0;
      const start = Math.max(0, current - 30);
      const encodedPath = this.activeRecording.filename
        .split("/")
        .map((part) => encodeURIComponent(part))
        .join("/");
      const qs = new URLSearchParams({
        start: start.toFixed(1),
        duration: "60",
      }).toString();
      const url = `/api/recordings/clip/${encodeURIComponent(this.activeRecording.camera_id)}/${encodedPath}?${qs}`;
      this.showToast("Menyiapkan potongan klip 60 detik...", "info");
      window.location.href = url;
    },

    async exportFaceEventClip(ev) {
      if (!ev) return;
      try {
        const qs = new URLSearchParams({ timestamp: ev.detected_at }).toString();
        const resp = await this.apiFetch(
          `/api/recordings/locate/${encodeURIComponent(ev.camera_id)}?${qs}`
        );
        const data = await resp.json().catch(() => ({}));
        if (!resp.ok) {
          this.showToast(
            data.error || "Rekaman video untuk waktu kejadian ini tidak ditemukan",
            "error"
          );
          return;
        }
        const start = Math.max(0, (Number(data.offset_secs) || 0) - 30);
        const encodedPath = data.segment.filename
          .split("/")
          .map((part) => encodeURIComponent(part))
          .join("/");
        const clipQs = new URLSearchParams({
          start: start.toFixed(1),
          duration: "60",
        }).toString();
        this.showToast("Mengunduh klip kejadian (±30 detik)...", "success");
        window.location.href = `/api/recordings/clip/${encodeURIComponent(ev.camera_id)}/${encodedPath}?${clipQs}`;
      } catch (err) {
        this.showToast(err.message || "Gagal mengunduh klip kejadian", "error");
      }
    },

    async togglePinRecording(seg) {
      try {
        const encodedPath = seg.filename
          .split("/")
          .map((part) => encodeURIComponent(part))
          .join("/");
        const nextPinned = !seg.is_pinned;
        const resp = await this.apiFetch(
          `/api/recordings/pin/${encodeURIComponent(seg.camera_id)}/${encodedPath}`,
          {
            method: "PATCH",
            headers: { "Content-Type": "application/json" },
            body: JSON.stringify({ pinned: nextPinned }),
          }
        );
        const data = await resp.json().catch(() => ({}));
        if (!resp.ok) {
          this.showToast(data.error || "Gagal mengubah status kunci rekaman", "error");
          return;
        }
        seg.is_pinned = !!data.is_pinned;
        this.showToast(
          seg.is_pinned
            ? "Rekaman dikunci (aman dari auto-hapus)"
            : "Kunci rekaman dilepas",
          "success"
        );
      } catch (err) {
        this.showToast(err.message || "Gagal mengubah status kunci rekaman", "error");
      }
    },

    async deleteRecordingSegment(seg) {
      try {
        const encodedPath = seg.filename
          .split("/")
          .map((part) => encodeURIComponent(part))
          .join("/");
        const resp = await this.apiFetch(
          `/api/recordings/${encodeURIComponent(seg.camera_id)}/${encodedPath}`,
          { method: "DELETE" }
        );
        if (!resp.ok) {
          const data = await resp.json().catch(() => ({}));
          this.showToast(data.error || "Gagal menghapus rekaman", "error");
          return;
        }
        if (this.activeRecording && this.activeRecording.filename === seg.filename) {
          this.activeRecording = null;
        }
        this.showToast("Klip rekaman dihapus", "success");
        await Promise.all([
          this.fetchStorageSummaries(),
          this.fetchCameraRecordings(seg.camera_id),
        ]);
      } catch (err) {
        this.showToast(err.message || "Gagal menghapus rekaman", "error");
      }
    },

    async runRecordingsCleanup() {
      this.cleaningRecordings = true;
      try {
        const resp = await this.apiFetch("/api/recordings/cleanup", { method: "POST" });
        const data = await resp.json().catch(() => ({}));
        if (!resp.ok) {
          this.showToast(data.error || "Gagal membersihkan kuota rekaman", "error");
          return;
        }
        if (data.deleted_files > 0) {
          this.showToast(
            `Berhasil menghapus ${data.deleted_files} file lama (${this.formatBytes(data.freed_bytes)} dibebaskan)`,
            "success"
          );
        } else {
          this.showToast("Semua kamera masih di bawah batas penyimpanan", "info");
        }
        await Promise.all([
          this.fetchStorageSummaries(),
          this.selectedRecCameraId ? this.fetchCameraRecordings(this.selectedRecCameraId) : Promise.resolve(),
        ]);
      } catch (err) {
        this.showToast(err.message || "Gagal membersihkan kuota rekaman", "error");
      } finally {
        this.cleaningRecordings = false;
      }
    },

    formatBytes(bytes) {
      const b = Number(bytes) || 0;
      if (b < 1024) return `${b} B`;
      if (b < 1024 * 1024) return `${(b / 1024).toFixed(1)} KB`;
      if (b < 1024 * 1024 * 1024) return `${(b / (1024 * 1024)).toFixed(1)} MB`;
      return `${(b / (1024 * 1024 * 1024)).toFixed(2)} GB`;
    },

    formatMbLabel(mb) {
      const val = Number(mb) || 0;
      if (val >= 1024 && val % 1024 === 0) return `${val / 1024} GB`;
      if (val >= 1024) return `${(val / 1024).toFixed(1)} GB`;
      return `${val} MB`;
    },

    formatRecordingTime(iso) {
      try {
        return new Date(iso).toLocaleString("id-ID", {
          day: "2-digit",
          month: "short",
          year: "numeric",
          hour: "2-digit",
          minute: "2-digit",
          second: "2-digit",
        });
      } catch (_) {
        return iso;
      }
    },

    // Face Detection History Tab
    startFacePolling() {
      this.stopFacePolling();
      this._facePollTimer = setInterval(() => {
        if (!this.authenticated || this.activeTab !== "faces") {
          this.stopFacePolling();
          return;
        }
        this.fetchFaceStats();
        this.fetchFaceEvents(true);
      }, 5000);
    },

    stopFacePolling() {
      if (this._facePollTimer) {
        clearInterval(this._facePollTimer);
        this._facePollTimer = null;
      }
    },

    async loadPlatesTab() {
      this.loadingPlates = true;
      try {
        const pageSize = 48;
        const params = new URLSearchParams({ limit: String(pageSize), offset: "0" });
        if (this.selectedPlateCameraId) params.set("camera_id", this.selectedPlateCameraId);
        if (this.plateSearchQuery.trim()) params.set("q", this.plateSearchQuery.trim());
        const [evResp, stResp] = await Promise.all([
          this.apiFetch(`/api/plates?${params.toString()}`),
          this.apiFetch("/api/plates/stats"),
        ]);
        if (evResp.ok) {
          const rows = await evResp.json();
          this.plateEvents = rows;
          this.hasMorePlates = rows.length >= pageSize;
        }
        if (stResp.ok) this.plateStats = await stResp.json();
      } catch (_) {}
      this.loadingPlates = false;
    },

    async loadMorePlates() {
      if (this.loadingMorePlates || !this.hasMorePlates) return;
      this.loadingMorePlates = true;
      try {
        const pageSize = 48;
        const params = new URLSearchParams({
          limit: String(pageSize),
          offset: String(this.plateEvents.length),
        });
        if (this.selectedPlateCameraId) params.set("camera_id", this.selectedPlateCameraId);
        if (this.plateSearchQuery.trim()) params.set("q", this.plateSearchQuery.trim());
        const resp = await this.apiFetch(`/api/plates?${params.toString()}`);
        if (resp.ok) {
          const rows = await resp.json();
          this.plateEvents = this.plateEvents.concat(rows);
          this.hasMorePlates = rows.length >= pageSize;
        }
      } catch (_) {}
      this.loadingMorePlates = false;
    },

    async scanCameraPlatesNow() {
      if (!this.selectedPlateCameraId) return;
      this.scanningPlateCameraId = this.selectedPlateCameraId;
      try {
        const resp = await this.apiFetch(
          `/api/plates/scan/${encodeURIComponent(this.selectedPlateCameraId)}`,
          { method: "POST" }
        );
        const data = await resp.json().catch(() => ({}));
        if (!resp.ok) {
          this.showToast(data.error || "Gagal memindai plat nomor", "error");
          return;
        }
        if (data.detected) {
          this.showToast(`Plat terdeteksi: ${data.plates.join(", ")}`, "success");
          await this.loadPlatesTab();
        } else {
          this.showToast("Tidak ada plat nomor terdeteksi pada frame saat ini", "info");
        }
      } catch (err) {
        this.showToast(err.message || "Gagal memindai plat nomor", "error");
      } finally {
        this.scanningPlateCameraId = null;
      }
    },

    async deletePlateEvent(ev) {
      try {
        const resp = await this.apiFetch(`/api/plates/${encodeURIComponent(ev.id)}`, {
          method: "DELETE",
        });
        if (!resp.ok) return;
        this.activePlateEvent = null;
        this.showToast("Riwayat plat nomor dihapus", "success");
        await this.loadPlatesTab();
      } catch (_) {}
    },

    async loadFacesTab() {
      await Promise.all([this.fetchFaceStats(), this.fetchFaceEvents(false)]);
    },

    async fetchFaceStats() {
      try {
        const resp = await this.apiFetch("/api/faces/stats");
        if (resp.ok) {
          this.faceStats = await resp.json();
        }
      } catch (_) {}
    },

    async fetchFaceEvents(silent = false) {
      if (!silent) {
        this.loadingFaces = true;
      }
      try {
        const pageSize = Math.max(48, this.faceEvents.length || 48);
        const params = new URLSearchParams({ limit: String(silent ? pageSize : 48), offset: "0" });
        if (this.selectedFaceCameraId) {
          params.set("camera_id", this.selectedFaceCameraId);
        }
        const resp = await this.apiFetch(`/api/faces?${params.toString()}`);
        if (resp.ok) {
          const rows = await resp.json();
          this.faceEvents = rows;
          this.hasMoreFaces = rows.length >= (silent ? pageSize : 48);
        } else if (!silent) {
          this.faceEvents = [];
          this.hasMoreFaces = false;
        }
      } catch (_) {
        if (!silent) {
          this.faceEvents = [];
          this.hasMoreFaces = false;
        }
      } finally {
        if (!silent) {
          this.loadingFaces = false;
        }
      }
    },

    async loadMoreFaces() {
      if (this.loadingMoreFaces || !this.hasMoreFaces) return;
      this.loadingMoreFaces = true;
      try {
        const pageSize = 48;
        const params = new URLSearchParams({
          limit: String(pageSize),
          offset: String(this.faceEvents.length),
        });
        if (this.selectedFaceCameraId) {
          params.set("camera_id", this.selectedFaceCameraId);
        }
        const resp = await this.apiFetch(`/api/faces?${params.toString()}`);
        if (resp.ok) {
          const rows = await resp.json();
          this.faceEvents = this.faceEvents.concat(rows);
          this.hasMoreFaces = rows.length >= pageSize;
        }
      } catch (_) {}
      this.loadingMoreFaces = false;
    },

    async selectFaceCameraFilter(cameraId) {
      this.selectedFaceCameraId = cameraId;
      await this.fetchFaceEvents();
    },

    async scanCameraFacesNow(cameraId) {
      const targetId = cameraId || this.selectedFaceCameraId || (this.cameras[0] ? this.cameras[0].id : "");
      if (!targetId) {
        this.showToast("Belum ada kamera untuk dipindai", "info");
        return;
      }
      this.scanningFaceCameraId = targetId;
      try {
        const resp = await this.apiFetch(`/api/faces/scan/${encodeURIComponent(targetId)}`, {
          method: "POST",
        });
        const data = await resp.json().catch(() => ({}));
        if (!resp.ok) {
          this.showToast(data.error || "Gagal memindai wajah", "error");
          return;
        }
        if (data.detected) {
          const pct = data.confidence ? `${Math.round(data.confidence * 100)}%` : "";
          this.showToast(`Terdeteksi ${data.face_count} wajah ${pct ? "(" + pct + ")" : ""}!`, "success");
          await this.loadFacesTab();
        } else {
          this.showToast("Tidak ada wajah terdeteksi pada frame saat ini", "info");
        }
      } catch (err) {
        this.showToast(err.message || "Gagal memindai wajah", "error");
      } finally {
        this.scanningFaceCameraId = null;
      }
    },

    async deleteFaceEvent(ev) {
      try {
        const resp = await this.apiFetch(`/api/faces/${encodeURIComponent(ev.id)}`, {
          method: "DELETE",
        });
        if (!resp.ok && resp.status !== 204) {
          const data = await resp.json().catch(() => ({}));
          this.showToast(data.error || "Gagal menghapus riwayat wajah", "error");
          return;
        }
        if (this.activeFaceEvent && this.activeFaceEvent.id === ev.id) {
          this.activeFaceEvent = null;
        }
        this.showToast("Foto riwayat wajah dihapus", "success");
        await this.loadFacesTab();
      } catch (err) {
        this.showToast(err.message || "Gagal menghapus riwayat wajah", "error");
      }
    },

    async clearFaceHistory() {
      const label = this.selectedFaceCameraId ? "kamera ini" : "semua kamera";
      if (!window.confirm(`Hapus seluruh riwayat foto wajah untuk ${label}?`)) return;
      try {
        const params = this.selectedFaceCameraId
          ? `?camera_id=${encodeURIComponent(this.selectedFaceCameraId)}`
          : "";
        const resp = await this.apiFetch(`/api/faces${params}`, { method: "DELETE" });
        const data = await resp.json().catch(() => ({}));
        if (!resp.ok) {
          this.showToast(data.error || "Gagal menghapus riwayat wajah", "error");
          return;
        }
        this.activeFaceEvent = null;
        this.showToast(`${data.deleted || 0} riwayat wajah berhasil dihapus`, "success");
        await this.loadFacesTab();
      } catch (err) {
        this.showToast(err.message || "Gagal menghapus riwayat wajah", "error");
      }
    },

    async installPwa() {
      if (!this.installPromptEvent) return;
      this.installPromptEvent.prompt();
      const choice = await this.installPromptEvent.userChoice;
      if (choice.outcome === "accepted") {
        this.showToast("RustEye siap dipasang di layar utama!", "success");
      }
      this.installPromptEvent = null;
    },

    editingCameraMaskedMain() {
      if (!this.editingCameraId) return "";
      const cam = this.cameras.find((c) => c.id === this.editingCameraId);
      return cam ? cam.main_stream_masked : "";
    },

    editingCameraMaskedSub() {
      if (!this.editingCameraId) return "";
      const cam = this.cameras.find((c) => c.id === this.editingCameraId);
      return cam && cam.sub_stream_masked ? cam.sub_stream_masked : "";
    },

    formatProbeSummary(res) {
      if (!res) return "";
      if (!res.online) return res.error || "Offline";
      const parts = [];
      if (res.width && res.height) parts.push(`${res.width}×${res.height}`);
      if (res.fps) parts.push(`${res.fps} FPS`);
      if (res.video_codec) parts.push(res.video_codec.toUpperCase());
      if (res.audio_codec) parts.push(`Audio ${res.audio_codec.toUpperCase()}`);
      parts.push(`${res.latency_ms}ms`);
      return parts.join(" • ");
    },
  };
};
