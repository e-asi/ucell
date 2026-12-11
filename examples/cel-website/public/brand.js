"use strict";
(() => {
    const reducedMotion = matchMedia("(prefers-reduced-motion: reduce)");
    let introduced = false;
    const states = {
        broadcasting: { light: "#ecdcff", tint: "#c19aff", shade: "#8058d3", zh: "紫色 · 广播", en: "Violet · broadcasting" },
        waiting: { light: "#fff0cc", tint: "#ffc16b", shade: "#b56c2c", zh: "琥珀色 · 等待", en: "Amber · waiting" },
        idle: { light: "#f4f5ff", tint: "#c4cad8", shade: "#777e90", zh: "银灰色 · 空闲", en: "Silver · idle" },
        ready: { light: "#cefffc", tint: "#5ee6dc", shade: "#258d9c", zh: "青色 · 就绪", en: "Aqua · ready" },
        running: { light: "#dceaff", tint: "#79a3ff", shade: "#4a69cc", zh: "蓝色 · 运行", en: "Blue · running" },
        done: { light: "#ebffd1", tint: "#a1df85", shade: "#51996a", zh: "绿色 · 完成", en: "Green · complete" }
    };
    const amber = { state: "waiting", x: 13, y: 8.8, radius: 5.3, sag: -4, launchDelay: 40 };
    const blue = { state: "running", x: 81, y: 27, radius: 6.9, sag: -3, launchDelay: 115 };
    const green = { state: "done", x: 62, y: 45, radius: 7.3, sag: 5, launchDelay: 195 };
    const satellites = [
        amber,
        { state: "idle", x: 23.5, y: 24.5, radius: 4.9, sag: 1, launchDelay: 30 },
        { state: "ready", x: 13.5, y: 43, radius: 5.6, sag: 11, launchDelay: 60 },
        blue, green
    ];
    // Milliseconds from first paint. Each recipient lights up when its own packet arrives.
    const firstSend = 900;
    const sendSpacing = 210;
    const broadcastTravel = 1120;
    const lastArrival = firstSend + (satellites.length - 1) * sendSpacing + broadcastTravel;
    const peerTravel = 760;
    const amberReplyAt = firstSend + satellites.indexOf(amber) * sendSpacing + broadcastTravel + 210;
    const amberReplyArrival = amberReplyAt + peerTravel;
    const requestAt = lastArrival + 200;
    const replyAt = requestAt + peerTravel + 230;
    const blueReceivesAt = replyAt + peerTravel;
    const relayAt = blueReceivesAt + 190;
    const hubReceivesAt = relayAt + peerTravel;
    const duration = hubReceivesAt + 420;
    const repliesToHub = new Map([
        [amber, amberReplyAt], [blue, relayAt]
    ]);
    function ramp(time, start, end) {
        return Math.min(1, Math.max(0, (time - start) / (end - start)));
    }
    function fill(ctx, path, color) {
        ctx.fillStyle = color;
        ctx.fill(new Path2D(path));
    }
    function line(ctx, path, color, width) {
        ctx.strokeStyle = color;
        ctx.lineWidth = width;
        ctx.stroke(new Path2D(path));
    }
    function board(ctx) {
        const face = ctx.createLinearGradient(24, 49, 62, 91);
        face.addColorStop(0, "#62558c");
        face.addColorStop(0.45, "#352d56");
        face.addColorStop(1, "#191d34");
        const edge = ctx.createLinearGradient(5, 70, 93, 79);
        edge.addColorStop(0, "#3f335f");
        edge.addColorStop(0.42, "#9772e8");
        edge.addColorStop(0.49, "#45396f");
        edge.addColorStop(1, "#30465f");
        fill(ctx, "M4 66 L51 49 L92 65 L92 70 Q92 72 89 73 L48 90 Q45 91.5 42 90 L7 76 Q4 75 4 72 Z", edge);
        const top = "M6 65 L46 48 Q49 46.7 52 48 L90 63.5 Q94 65.2 90 67 L48 85 Q45 86.4 42 85 L6 70 Q.5 67.4 6 65 Z";
        fill(ctx, top, face);
        line(ctx, top, "#b5a2e5", 1.5);
        // Route the traces around the central pad along the board's axes.
        line(ctx, "M14 67 L26 62 L32 62 L38 64.5 M23 72 L29.5 69.3 L36 69.3 L41 67.2", "#9684b9", 1.6);
        line(ctx, "M51.5 53.5 L60 57 L60 59.5 L72 64.5 L72 67.5 L59.5 73 L53.5 73 L41 78.3", "#8584ae", 1.45);
        line(ctx, "M46 69.5 L46 71.5 L38 75 L34.5 75 M65 58 L68 59.3 L73 59.3 L80 62.3", "#8584ae", 0.95);
        // Plated vias appear elliptical in this view, with the dark bore visible.
        ctx.fillStyle = "#302942";
        ctx.strokeStyle = "#b6a1ed";
        ctx.lineWidth = 1.1;
        for (const [x, y] of [[14, 67], [23, 72], [51.5, 53.5], [41, 78.3]]) {
            ctx.beginPath();
            ctx.ellipse(x, y, 2.1, 1.4, 0, 0, Math.PI * 2);
            ctx.fill();
            ctx.stroke();
        }
        line(ctx, "M20 75 L41 83 M50 86 L71 77", "#b6a1ed", 1);
        fill(ctx, "M36 64 L45 60.3 Q47 59.4 49 60.3 L57 63.7 Q59.5 65 57 66.2 L48 70 Q46.5 70.6 45 70 L36 66.3 Q33.5 65 36 64 Z", "#bba4ff");
        fill(ctx, "M39 65 L47 61.8 L54.7 65 L47 68.4 Z", "#493875");
    }
    function sphere(ctx, point, radius, state, highlight = 0) {
        const { x, y } = point;
        const metal = ctx.createRadialGradient(x - 0.4 * radius, y - 0.5 * radius, 0.04 * radius, x + 0.02 * radius, y + 0.1 * radius, 1.25 * radius);
        metal.addColorStop(0, "#fffaff");
        const color = states[state];
        metal.addColorStop(0.24, color.light);
        metal.addColorStop(0.58, color.tint);
        metal.addColorStop(0.82, color.shade);
        metal.addColorStop(1, color.tint);
        ctx.beginPath();
        ctx.arc(x, y, radius, 0, 2 * Math.PI);
        ctx.fillStyle = metal;
        ctx.fill();
        if (highlight > 0.001) {
            ctx.save();
            ctx.globalAlpha = highlight;
            ctx.fillStyle = color.light;
            ctx.fill();
            ctx.restore();
        }
    }
    function halo(ctx, p, radius, color, intensity) {
        if (intensity < 0.01)
            return;
        const glow = ctx.createRadialGradient(p.x, p.y, 0, p.x, p.y, radius);
        glow.addColorStop(0, "#ffffff");
        glow.addColorStop(0.48, color);
        glow.addColorStop(1, color + "00");
        ctx.save();
        ctx.globalAlpha = intensity;
        ctx.fillStyle = glow;
        ctx.fillRect(p.x - radius, p.y - radius, radius * 2, radius * 2);
        ctx.restore();
    }
    function filament(ctx, from, to, sag, reveal, pulse, track = "#c3b3f4", packet = "#ece0ff") {
        if (reveal <= 0)
            return;
        const mid = { x: (from.x + to.x) / 2, y: (from.y + to.y) / 2 + sag };
        const onCurve = (t) => ({
            x: from.x + (to.x - from.x) * t,
            y: (1 - t) ** 2 * from.y + 2 * (1 - t) * t * mid.y + t * t * to.y
        });
        const end = onCurve(reveal);
        ctx.beginPath();
        ctx.moveTo(from.x, from.y);
        ctx.quadraticCurveTo(from.x + (mid.x - from.x) * reveal, from.y + (mid.y - from.y) * reveal, end.x, end.y);
        ctx.strokeStyle = "#a29ae336";
        ctx.lineWidth = 5.4;
        ctx.stroke();
        ctx.strokeStyle = track;
        ctx.lineWidth = 1.8;
        ctx.stroke();
        if (pulse > 0 && pulse < 1) {
            const p = onCurve(pulse);
            const tail = onCurve(Math.max(0, pulse - 0.19));
            line(ctx, `M${tail.x} ${tail.y} L${p.x} ${p.y}`, packet, 2.9);
            ctx.fillStyle = "#efffff";
            ctx.beginPath();
            ctx.arc(p.x, p.y, 2.45, 0, 2 * Math.PI);
            ctx.fill();
        }
    }
    function draw(ctx, progress) {
        const elapsed = progress * duration;
        const scale = ctx.canvas.width / 96;
        ctx.setTransform(scale, 0, 0, scale, 0, 0);
        ctx.clearRect(0, 0, 96, 96);
        ctx.lineCap = "round";
        ctx.lineJoin = "round";
        board(ctx);
        const contact = { x: 47, y: 64 };
        const ignition = ramp(elapsed, 0, 460);
        if (ignition < 1) {
            ctx.save();
            ctx.globalAlpha = 1 - ignition;
            ctx.translate(contact.x, contact.y + 1);
            ctx.scale(1 + ignition * 3, 1 + ignition * 3);
            line(ctx, "M-6 0 L0 -2.5 L6 0 L0 2.5 Z", "#d6c2ff", 1);
            ctx.restore();
        }
        if (elapsed <= 45)
            return;
        // The nodes rise from their shared pad and stay at their final height.
        function launch(x, y, delay) {
            const t = ramp(elapsed, 45 + delay, 765 + delay);
            const spread = 1 - (1 - t) ** 2;
            const rise = 1 - (1 - t) ** 3;
            return { x: contact.x + (x - contact.x) * spread, y: contact.y + (y - contact.y) * rise };
        }
        const hub = launch(48, 22, 0);
        const receivers = satellites.map((node, index) => ({
            node,
            point: launch(node.x, node.y, node.launchDelay),
            sendAt: firstSend + index * sendSpacing
        }));
        const spread = 0.12 + 0.88 * ramp(elapsed, 45, 490);
        for (const { node, point, sendAt } of receivers) {
            const link = ramp(elapsed, sendAt - 300, sendAt + 120);
            const returnAt = repliesToHub.get(node);
            if (returnAt !== undefined && elapsed > returnAt && elapsed < returnAt + peerTravel) {
                const reply = ramp(elapsed, returnAt, returnAt + peerTravel);
                filament(ctx, point, hub, node.sag, link, reply, undefined, states[node.state].tint);
            }
            else {
                const packet = ramp(elapsed, sendAt, sendAt + broadcastTravel);
                filament(ctx, hub, point, node.sag, link, packet);
            }
        }
        // The reply follows the outgoing curve in reverse after the green node receives the message.
        const peerLink = ramp(elapsed, lastArrival, requestAt);
        if (elapsed < replyAt) {
            filament(ctx, blue, green, 15, peerLink, ramp(elapsed, requestAt, requestAt + peerTravel), "#91b9c1", states.running.tint);
        }
        else {
            filament(ctx, green, blue, 15, peerLink, ramp(elapsed, replyAt, replyAt + peerTravel), "#91b9c1", states.done.tint);
        }
        halo(ctx, green, 15, states.done.tint, 0.6 * Math.sin(Math.PI * ramp(elapsed, requestAt + peerTravel, replyAt)));
        halo(ctx, blue, 15, states.running.tint, 0.6 * Math.sin(Math.PI * ramp(elapsed, blueReceivesAt, relayAt)));
        for (const { node, point, sendAt } of receivers) {
            const sinceArrival = elapsed - (sendAt + broadcastTravel);
            const arrival = 0.64 * Math.sin(Math.PI * ramp(sinceArrival, 0, 300));
            halo(ctx, point, node.radius * 2.3, states[node.state].tint, arrival);
            sphere(ctx, point, node.radius * spread, node.state);
        }
        const emission = 0.78 * Math.sin(Math.PI * ramp(elapsed, firstSend - 250, firstSend + (satellites.length - 1) * sendSpacing));
        halo(ctx, hub, 17, states.broadcasting.tint, emission);
        const acknowledgement = Math.sin(Math.PI * ramp(elapsed, amberReplyArrival, amberReplyArrival + 280));
        halo(ctx, hub, 18, states.waiting.tint, 0.75 * acknowledgement);
        const finalPulse = Math.sin(Math.PI * ramp(elapsed, hubReceivesAt, duration));
        halo(ctx, hub, 20, states.broadcasting.tint, 0.85 * finalPulse);
        sphere(ctx, hub, 9.2 * spread, "broadcasting", 0.55 * finalPulse);
    }
    class CelSignal extends HTMLElement {
        canvas = document.createElement("canvas");
        ctx = this.canvas.getContext("2d");
        frame = 0;
        link = null;
        connectedCallback() {
            this.link = this.closest("a");
            if (this.link) {
                const lang = document.documentElement.lang.startsWith("zh") ? "zh" : "en";
                const legend = Object.values(states).map(state => state[lang]).join(lang === "zh" ? "，" : ", ");
                this.link.setAttribute("aria-description", legend);
            }
            if (!this.ctx)
                return;
            this.canvas.width = this.canvas.height = 192;
            this.replaceChildren(this.canvas);
            this.link?.addEventListener("pointerenter", this.play);
            this.link?.addEventListener("focus", this.play);
            reducedMotion.addEventListener("change", this.still);
            this.still();
            if (!introduced && this.closest("header")) {
                introduced = true;
                this.play();
            }
        }
        disconnectedCallback() {
            cancelAnimationFrame(this.frame);
            this.frame = 0;
            this.link?.removeEventListener("pointerenter", this.play);
            this.link?.removeEventListener("focus", this.play);
            reducedMotion.removeEventListener("change", this.still);
        }
        still = () => {
            cancelAnimationFrame(this.frame);
            this.frame = 0;
            if (this.ctx)
                draw(this.ctx, 1);
        };
        play = () => {
            const ctx = this.ctx;
            if (!ctx || reducedMotion.matches || this.frame)
                return;
            const start = performance.now();
            const tick = (now) => {
                const time = ramp(now - start, 0, duration);
                draw(ctx, time);
                this.frame = time < 1 ? requestAnimationFrame(tick) : 0;
            };
            tick(start);
        };
    }
    customElements.define("cel-signal", CelSignal);
})();
