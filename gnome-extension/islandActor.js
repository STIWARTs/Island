// Cutie island actor for GNOME Shell 50 (St / Clutter).
// Manages collapsed/expanded geometry, hover dwell delays, and top-center layout.

import Clutter from 'gi://Clutter';
import GLib from 'gi://GLib';
import GObject from 'gi://GObject';
import St from 'gi://St';

const COLLAPSED_WIDTH = 160;
const COLLAPSED_HEIGHT = 32;
const EXPANDED_WIDTH = 540;
const EXPANDED_HEIGHT = 210;
const ANIM_MS = 180;

export const IslandActor = GObject.registerClass(
class CutieIslandActor extends St.BoxLayout {
    _init(callbacks) {
        super._init({
            style_class: 'cutie-island',
            vertical: true,
            reactive: true,
            can_focus: true,
            track_hover: true,
            x_align: Clutter.ActorAlign.CENTER,
            y_align: Clutter.ActorAlign.START,
            clip_to_allocation: true,
        });

        this._callbacks = callbacks ?? {};
        this._expanded = false;
        this._status = 'offline';
        this._statusMessage = 'Cutie backend is not running';
        this._state = {};
        this._capabilities = {};
        this._anchorCenterX = 0;
        this._anchorTopY = 0;
        this._hoverOpenDelayMs = 250;
        this._collapseDelayMs = 300;
        this._openTimeoutId = 0;
        this._closeTimeoutId = 0;
        this._hoverSignalId = 0;
        this._destroySignalId = 0;

        this.set_size(COLLAPSED_WIDTH, COLLAPSED_HEIGHT);

        this._buildCollapsed();
        this._buildExpanded();
        this._syncView();

        this._hoverSignalId = this.connect('notify::hover', () => this._onHoverChanged());
        this._destroySignalId = this.connect('destroy', () => this._cleanup());
    }

    _buildCollapsed() {
        this._collapsedBox = new St.BoxLayout({
            style_class: 'cutie-collapsed-row',
            vertical: false,
            x_align: Clutter.ActorAlign.CENTER,
            y_align: Clutter.ActorAlign.CENTER,
            y_expand: true,
        });

        this._statusDot = new St.Widget({
            style_class: 'cutie-status-dot offline',
            y_align: Clutter.ActorAlign.CENTER,
        });

        this._collapsedLabel = new St.Label({
            style_class: 'cutie-collapsed-text',
            text: 'Cutie',
            y_align: Clutter.ActorAlign.CENTER,
        });

        this._collapsedBox.add_child(this._statusDot);
        this._collapsedBox.add_child(this._collapsedLabel);
        this.add_child(this._collapsedBox);
    }

    _buildExpanded() {
        this._expandedBox = new St.BoxLayout({
            style_class: 'cutie-expanded-content',
            vertical: true,
            x_expand: true,
            y_expand: true,
            visible: false,
        });

        const header = new St.BoxLayout({
            style_class: 'cutie-header',
            vertical: false,
            x_expand: true,
        });

        this._headerTitle = new St.Label({
            style_class: 'cutie-title',
            text: 'Cutie',
            x_expand: true,
            y_align: Clutter.ActorAlign.CENTER,
        });

        this._headerStatus = new St.Label({
            style_class: 'cutie-subtitle',
            text: 'Offline',
            y_align: Clutter.ActorAlign.CENTER,
        });

        header.add_child(this._headerTitle);
        header.add_child(this._headerStatus);
        this._expandedBox.add_child(header);

        this._bodyBox = new St.BoxLayout({
            vertical: true,
            x_expand: true,
            y_expand: true,
        });
        this._expandedBox.add_child(this._bodyBox);

        this._hintBox = new St.BoxLayout({
            style_class: 'cutie-hint-box',
            vertical: true,
            x_expand: true,
        });
        this._hintTitle = new St.Label({
            style_class: 'cutie-body-text',
            text: 'Cutie Linux backend is not connected.',
        });
        this._hintCmd = new St.Label({
            style_class: 'cutie-mono',
            text: 'Start backend: poni',
        });
        this._hintBox.add_child(this._hintTitle);
        this._hintBox.add_child(this._hintCmd);
        this._bodyBox.add_child(this._hintBox);

        this._readyBox = new St.BoxLayout({
            style_class: 'cutie-hint-box',
            vertical: true,
            x_expand: true,
            visible: false,
        });
        this._clockLabel = new St.Label({
            style_class: 'cutie-title',
            text: '',
        });
        this._dateLabel = new St.Label({
            style_class: 'cutie-subtitle',
            text: '',
        });
        this._capsLabel = new St.Label({
            style_class: 'cutie-body-text',
            text: '',
        });
        this._readyBox.add_child(this._clockLabel);
        this._readyBox.add_child(this._dateLabel);
        this._readyBox.add_child(this._capsLabel);
        this._bodyBox.add_child(this._readyBox);

        this.add_child(this._expandedBox);
    }

    setAnchor(centerX, topY) {
        this._anchorCenterX = centerX;
        this._anchorTopY = topY;
        const targetWidth = this._expanded ? EXPANDED_WIDTH : COLLAPSED_WIDTH;
        this.set_position(Math.round(centerX - targetWidth / 2), Math.round(topY));
    }

    setStatus(status, message) {
        this._status = status || 'offline';
        this._statusMessage = message || '';
        this._syncView();
    }

    applySnapshot(snapshot) {
        this._state = { ...this._state, ...snapshot };
        if (typeof snapshot.hover_delay_ms === 'number')
            this._hoverOpenDelayMs = Math.max(50, Math.min(2000, snapshot.hover_delay_ms));
        if (typeof snapshot.collapse_delay_ms === 'number')
            this._collapseDelayMs = Math.max(100, Math.min(2000, snapshot.collapse_delay_ms));
        this._syncView();
    }

    setCapabilities(caps) {
        this._capabilities = { ...caps };
        this._syncView();
    }

    _syncView() {
        const dotClass = this._status === 'ready'
            ? 'ready'
            : (this._status === 'offline' ? 'offline' : 'error');
        this._statusDot.set_style_class_name(`cutie-status-dot ${dotClass}`);

        if (this._status === 'ready') {
            const clockText = this._state.clock_text || 'Cutie';
            this._collapsedLabel.text = clockText;
            this._headerStatus.text = this._state.activity || 'idle';
            this._clockLabel.text = clockText;
            this._dateLabel.text = this._state.date_text || '';
            const enabled = Object.entries(this._capabilities)
                .filter(([, ok]) => Boolean(ok))
                .map(([name]) => name);
            this._capsLabel.text = enabled.length > 0
                ? `Active features: ${enabled.join(', ')}`
                : 'Backend connected';
            this._hintBox.visible = false;
            this._readyBox.visible = true;
        } else {
            this._collapsedLabel.text = this._status === 'incompatible' ? 'Cutie (!)' : 'Cutie';
            this._headerStatus.text = this._status;
            this._hintTitle.text = this._statusMessage || 'Cutie Linux backend is not connected.';
            this._hintBox.visible = true;
            this._readyBox.visible = false;
        }
    }

    _onHoverChanged() {
        if (this.hover) {
            this._cancelClose();
            if (!this._expanded && this._openTimeoutId === 0) {
                this._openTimeoutId = GLib.timeout_add(
                    GLib.PRIORITY_DEFAULT,
                    this._hoverOpenDelayMs,
                    () => {
                        this._openTimeoutId = 0;
                        this._setExpanded(true);
                        return GLib.SOURCE_REMOVE;
                    }
                );
            }
        } else {
            this._cancelOpen();
            if (this._expanded && this._closeTimeoutId === 0) {
                this._closeTimeoutId = GLib.timeout_add(
                    GLib.PRIORITY_DEFAULT,
                    this._collapseDelayMs,
                    () => {
                        this._closeTimeoutId = 0;
                        this._setExpanded(false);
                        return GLib.SOURCE_REMOVE;
                    }
                );
            }
        }
    }

    _setExpanded(expanded) {
        if (this._expanded === expanded)
            return;
        this._expanded = expanded;

        const targetW = expanded ? EXPANDED_WIDTH : COLLAPSED_WIDTH;
        const targetH = expanded ? EXPANDED_HEIGHT : COLLAPSED_HEIGHT;
        const targetX = Math.round(this._anchorCenterX - targetW / 2);

        if (expanded) {
            this.add_style_class_name('expanded');
            this._collapsedBox.visible = false;
            this._expandedBox.visible = true;
        } else {
            this.remove_style_class_name('expanded');
            this._expandedBox.visible = false;
            this._collapsedBox.visible = true;
        }

        this.ease({
            x: targetX,
            y: Math.round(this._anchorTopY),
            width: targetW,
            height: targetH,
            duration: ANIM_MS,
            mode: Clutter.AnimationMode.EASE_OUT_QUAD,
        });

        this._callbacks.onExpandedChanged?.(expanded);
    }

    _cancelOpen() {
        if (this._openTimeoutId !== 0) {
            GLib.source_remove(this._openTimeoutId);
            this._openTimeoutId = 0;
        }
    }

    _cancelClose() {
        if (this._closeTimeoutId !== 0) {
            GLib.source_remove(this._closeTimeoutId);
            this._closeTimeoutId = 0;
        }
    }

    _cleanup() {
        this._cancelOpen();
        this._cancelClose();

        if (this._hoverSignalId !== 0) {
            this.disconnect(this._hoverSignalId);
            this._hoverSignalId = 0;
        }
        if (this._destroySignalId !== 0) {
            this.disconnect(this._destroySignalId);
            this._destroySignalId = 0;
        }
    }
});
