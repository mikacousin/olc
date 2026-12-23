# -*- coding: utf-8 -*-
# Open Lighting Console
# Copyright (c) 2026 Mika Cousin <mika.cousin@gmail.com>
#
# This program is free software: you can redistribute it and/or modify
# it under the terms of the GNU General Public License as published by
# the Free Software Foundation, either version 3 of the License, or
# (at your option) any later version.
# This program is distributed in the hope that it will be useful,
# but WITHOUT ANY WARRANTY; without even the implied warranty of
# MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the
# GNU General Public License for more details.
# You should have received a copy of the GNU General Public License
# along with this program. If not, see <http://www.gnu.org/licenses/>.
import asyncio
import json
import threading
import time
from dataclasses import dataclass, field
from typing import Any, Callable, Iterable, Mapping

import numpy as np

from olc.dmx_engine.artnet import ArtNetManager
from olc.dmx_engine.artnet.artnet import Sender as ArtNetSenderClass
from olc.dmx_engine.artnet.protocol import ArtPollReply
from olc.dmx_engine.dmxloop import DMXLoop
from olc.dmx_engine.enttec import DmxUsbProManager, resolve_port
from olc.dmx_engine.mergers import HTPMerger, LTPMerger
from olc.dmx_engine.patch_snapshot import PatchSnapshotServer
from olc.dmx_engine.sacn import SacnManager
from olc.dmx_engine.sacn.merge import SacnMerger
from olc.dmx_engine.senders import ArtNetSender, DmxUsbProSender, SACNSender
from olc.dmx_engine.universe_config import (
    DmxUsbProSettings,
    Protocol,
    UniverseConfig,
    UniverseMap,
)
from olc.dmx_engine.universe_data import DMXUniverse


class NetworkLoopThread(threading.Thread):
    """A thread dedicated to running an asyncio event loop for background network IO."""

    def __init__(self) -> None:
        super().__init__(name="NetworkLoop", daemon=True)
        self.loop = asyncio.new_event_loop()
        self.ready = threading.Event()

    def run(self) -> None:
        """Run the asyncio event loop."""
        asyncio.set_event_loop(self.loop)
        self.ready.set()
        self.loop.run_forever()

    def stop(self) -> None:
        """Stop the loop and join the thread."""
        self.loop.call_soon_threadsafe(self.loop.stop)
        self.join()


@dataclass
class _RuntimeSlot:
    """Groups all runtime components for a single DMX universe."""

    universe: DMXUniverse
    htp_merger: HTPMerger | None = field(default=None)
    ltp_merger: LTPMerger | None = field(default=None)
    senders: list[ArtNetSender | SACNSender | DmxUsbProSender] = field(
        default_factory=list
    )


def _build_senders(  # pylint: disable=unexpected-keyword-arg,too-many-arguments,too-many-positional-arguments
    config: UniverseConfig,
    artnet_manager: ArtNetManager | None = None,
    dest_ip: str = "255.255.255.255",
    sacn_multicast: bool = True,
    dmx_usb_pro_manager: DmxUsbProManager | None = None,
    sacn_cid: bytes = b"",
) -> list[ArtNetSender | SACNSender | DmxUsbProSender]:
    """Create the network senders described by a UniverseConfig."""
    senders: list[ArtNetSender | SACNSender | DmxUsbProSender] = []
    if Protocol.ARTNET in config.protocols:
        # Compute Art-Net universe from net/sub/universe
        artnet_universe = (
            (config.artnet.net << 8) | (config.artnet.sub << 4) | config.universe_id
        )
        senders.append(
            ArtNetSender(
                ip=dest_ip,
                universe=artnet_universe,
                manager=artnet_manager,
                sync_active=config.artnet.sync_active,
            )
        )
    if Protocol.SACN in config.protocols:
        senders.append(
            SACNSender(
                universe=config.universe_id,
                priority=config.sacn.priority,
                sync_address=config.sacn.sync_address,
                multicast=sacn_multicast,
                ip=dest_ip,
                cid=sacn_cid,
            )
        )
    if Protocol.DMX_USB_PRO in config.protocols and dmx_usb_pro_manager is not None:
        senders.append(
            DmxUsbProSender(
                manager=dmx_usb_pro_manager,
                port_index=config.dmx_usb_pro.port_index,
            )
        )
    return senders


class CoreEngine:  # pylint: disable=too-many-instance-attributes,too-many-branches,protected-access,unexpected-keyword-arg
    """
    Orchestrates DMX output for all universes declared in a UniverseMap.

    A single DMXLoop thread drives all universes at the target frequency.
    Each universe has its own DMXUniverse buffer and optional merger components.

    Usage::

        universe_map = UniverseMap(8)
        universe_map.enable_protocol(1, Protocol.ARTNET)

        engine = CoreEngine(universe_map, hz=44.0)
        engine.start()

        engine.set_channels(1, {0: 255, 1: 128})

        engine.stop()
    """

    def __init__(  # pylint: disable=too-many-arguments,too-many-positional-arguments
        self,
        universe_map: UniverseMap,
        hz: float = 44.0,
        monitor_port: int | None = None,
        monitor_fps: float = 60.0,
        no_listen: bool = False,
        loopback: bool = False,
        no_transmit: bool = False,
    ) -> None:
        self._map = universe_map
        self._lock = threading.RLock()
        self._no_listen = no_listen
        self._loopback = loopback
        self._no_transmit = no_transmit

        # Raise soft open files limit to support 1024+ universes
        try:
            import resource  # pylint: disable=import-outside-toplevel

            hard = resource.getrlimit(resource.RLIMIT_NOFILE)[1]
            resource.setrlimit(resource.RLIMIT_NOFILE, (hard, hard))
        except (ImportError, OSError):
            pass

        # Start network event loop thread
        self._network_thread = NetworkLoopThread()
        self._network_thread.start()
        self._network_thread.ready.wait()

        # Initialize Art-Net manager
        self._artnet_manager = ArtNetManager(
            universe_map,
            on_dmx_received=self._on_artnet_dmx_received,
            loop=self._network_thread.loop,
        )

        # Initialize sACN manager
        self._sacn_manager = SacnManager(
            universe_map,
            on_dmx_received=self._on_sacn_dmx_received,
            loop=self._network_thread.loop,
            no_transmit=no_transmit,
            no_listen=no_listen,
        )

        # Initialize DMX USB Pro managers registry
        self._dmx_usb_pro_managers: dict[str, DmxUsbProManager] = {}
        self.notify_enttec: Callable | None = None
        self.notify_dmx_in: Callable[[int, list[int]], None] | None = None
        self._artnet_rx: dict[int, np.ndarray] = {}
        self._sacn_rx: dict[int, np.ndarray] = {}

        # Build one runtime slot per universe declared in the map
        self._slots: dict[int, _RuntimeSlot] = {}
        for config in universe_map:
            dmx_usb_pro_manager = None
            if not no_transmit and Protocol.DMX_USB_PRO in config.protocols:
                port = resolve_port(config.dmx_usb_pro.port)
                if port not in self._dmx_usb_pro_managers:
                    dmx_usb_pro_manager = DmxUsbProManager(
                        port=port,
                        loop=self._network_thread.loop,
                        configs_provider=lambda p=port: self._get_dmx_usb_pro_configs(
                            p
                        ),
                    )
                    dmx_usb_pro_manager.notify = lambda action, *args, p=port: (
                        self._notify_enttec_for_port(p, action, *args)
                    )
                    self._dmx_usb_pro_managers[port] = dmx_usb_pro_manager
                else:
                    dmx_usb_pro_manager = self._dmx_usb_pro_managers[port]

            self._slots[config.universe_id] = _RuntimeSlot(
                universe=DMXUniverse(config.universe_id),
                senders=[]
                if no_transmit
                else _build_senders(
                    config,
                    self._artnet_manager,
                    dest_ip="127.0.0.1" if loopback else "255.255.255.255",
                    sacn_multicast=not loopback,
                    dmx_usb_pro_manager=dmx_usb_pro_manager,
                    sacn_cid=self._sacn_manager._cid,
                ),
            )

        self._loop = DMXLoop(send_fn=self._send_all, hz=hz)

        # ZeroMQ monitoring setup
        self._zmq_ctx = None
        self._zmq_pub = None
        self._monitor_interval = 1.0 / monitor_fps if monitor_fps > 0 else 0.0
        self._last_monitor_time = 0.0
        # Patch snapshots for external viewers (REP on monitor_port + 1)
        self._patch_server: PatchSnapshotServer | None = None
        self._virtual_frames: dict[int, np.ndarray] = {}

        if monitor_port is not None:
            try:
                import zmq  # pylint: disable=import-outside-toplevel

                self._zmq_ctx = zmq.Context()
                self._zmq_pub = self._zmq_ctx.socket(zmq.PUB)
                self._zmq_pub.bind(f"tcp://127.0.0.1:{monitor_port}")
            except Exception as err:  # pylint: disable=broad-exception-caught
                print(
                    "[ZMQ] Warning: Failed to bind to monitor port"
                    f" {monitor_port} ({err})."
                )
                self._zmq_pub = None
                self._zmq_ctx = None
            else:
                self._patch_server = PatchSnapshotServer(monitor_port + 1)

    def publish_patch(
        self,
        devices: Iterable[Any],
        stage: object = None,
        scenery_count: int = 0,
        plot_fixtures: Iterable[Any] = (),
        catalog: Iterable[Any] = (),
        lighting_pipes: Iterable[Any] = (),
        draperies: Iterable[Any] = (),
        focus_points: Iterable[Any] = (),
        annotations: Iterable[Any] = (),
        plan_layers: Iterable[Any] = (),
        plan_underlays: Iterable[Any] = (),
        scene_objects: Iterable[Any] = (),
        scene_assets: Mapping[str, Any] | None = None,
    ) -> None:
        """Publish a new patch snapshot for external viewers.

        Call from the thread that owns the PatchManager, after each patch
        change. The new version is announced in the monitor metadata.
        """
        if self._patch_server is not None:
            self._patch_server.update(
                devices,
                stage=stage,
                scenery_count=scenery_count,
                plot_fixtures=plot_fixtures,
                catalog=catalog,
                lighting_pipes=lighting_pipes,
                draperies=draperies,
                focus_points=focus_points,
                annotations=annotations,
                plan_layers=plan_layers,
                plan_underlays=plan_underlays,
                scene_objects=scene_objects,
                scene_assets=scene_assets,
            )

    def get_virtual_viz_routes(
        self,
    ) -> tuple[list[tuple[Any, Any, int, int]], list[int]]:
        """Return ``(routes, virtual_universes)`` for unpatched preview devices."""
        if self._patch_server is None:
            return [], []
        return self._patch_server.virtual_routes

    def set_virtual_frames(self, frames: dict[int, np.ndarray]) -> None:
        """Store ZMQ-only preview frames for unpatched devices (no DMX output)."""
        copied = {
            int(uid): np.asarray(arr, dtype=np.uint8).copy()
            for uid, arr in frames.items()
        }
        with self._lock:
            self._virtual_frames = copied

    def set_command_handler(
        self,
        handler: Callable[[dict[str, Any]], dict[str, Any] | bytes] | None,
    ) -> None:
        """Register callback for external viewer commands on monitor_port + 1."""
        if self._patch_server is not None:
            self._patch_server.set_command_handler(handler)

    def start(self) -> None:
        """Start the DMX output loop."""
        if self._patch_server is not None:
            try:
                self._patch_server.start()
            except Exception as err:  # pylint: disable=broad-exception-caught
                print(f"[ZMQ] Warning: patch snapshot server disabled ({err}).")
                self._patch_server = None
        if self._artnet_manager is not None and any(
            Protocol.ARTNET in c.protocols for c in self._map
        ):
            self._artnet_manager.start()
        if self._sacn_manager is not None and any(
            Protocol.SACN in c.protocols for c in self._map
        ):
            self._sacn_manager.start()
        for manager in self._dmx_usb_pro_managers.values():
            manager.start()
        if not self._no_transmit:
            self._loop.start()

    def stop(self, timeout: float = 2.0) -> None:
        """Stop the DMX output loop."""
        self._loop.stop(timeout=timeout)
        if self._artnet_manager is not None:
            self._artnet_manager.stop()
        if self._sacn_manager is not None:
            self._sacn_manager.stop()
        for manager in self._dmx_usb_pro_managers.values():
            manager.stop()
        if self._network_thread is not None:
            self._network_thread.stop()
        if self._patch_server is not None:
            self._patch_server.stop()
        if self._zmq_pub is not None:
            try:
                shutdown_meta = json.dumps(
                    {
                        "hz": 0.0,
                        "frames": self.frame_count,
                        "protocols": [],
                        "deleted": True,
                        "status": "shutdown",
                        "active_universes": [],
                    }
                ).encode("utf-8")
                with self._lock:
                    slots_keys = list(self._slots.keys())
                for uid in slots_keys:
                    self._zmq_pub.send_multipart(
                        [f"universe:{uid}".encode("ascii"), shutdown_meta, b""]
                    )
                self._zmq_pub.send_multipart([b"system", shutdown_meta, b""])
            except Exception:  # pylint: disable=broad-exception-caught
                pass
            self._zmq_pub.close()
        if self._zmq_ctx is not None:
            self._zmq_ctx.term()

    @property
    def is_running(self) -> bool:
        """Returns True if the loop is active."""
        return self._loop.is_running

    @property
    def universe_map(self) -> UniverseMap:
        """Return the UniverseMap configuration."""
        return self._map

    @property
    def artnet_manager(self) -> ArtNetManager:
        """Return the Art-Net manager."""
        return self._artnet_manager

    def get_artnet_devices_snapshot(self) -> list[list[str]]:
        """Return a thread-safe snapshot of discovered Art-Net devices."""
        return self._artnet_manager.get_devices_snapshot()

    @property
    def sacn_manager(self) -> SacnManager:
        """Return the sACN manager."""
        return self._sacn_manager

    def set_notification_callbacks(
        self,
        *,
        artnet: Callable | None = None,
        sacn: Callable | None = None,
        enttec: Callable | None = None,
        dmx_in: Callable[[int, list[int]], None] | None = None,
    ) -> None:
        """Register notification callbacks for network and USB DMX outputs."""
        self._artnet_manager.notify = artnet
        self._sacn_manager.notify = sacn
        self.notify_enttec = enttec
        self.notify_dmx_in = dmx_in

    def __enter__(self) -> "CoreEngine":
        self.start()
        return self

    def __exit__(self, *_: object) -> None:
        self.stop()

    def universe(self, uid: int) -> DMXUniverse:
        """Return the DMXUniverse buffer for a given universe id."""
        return self._get_slot(uid).universe

    def _add_htp_merger(self, uid: int, num_sources: int) -> None:
        """Attach an HTPMerger to a universe slot."""
        slot = self._get_slot(uid)
        with self._lock:
            slot.htp_merger = HTPMerger(num_sources)

    def _add_ltp_merger(self, uid: int, num_sources: int) -> None:
        """Attach an LTPMerger to a universe slot."""
        slot = self._get_slot(uid)
        with self._lock:
            slot.ltp_merger = LTPMerger(num_sources)

    def _get_dmx_usb_pro_configs(self, port: str) -> list[DmxUsbProSettings]:
        """Get all active DMX USB Pro configurations for a given port."""
        configs = []
        for c in self._map:
            if not self._no_transmit and Protocol.DMX_USB_PRO in c.protocols:
                if resolve_port(c.dmx_usb_pro.port) == port:
                    configs.append(c.dmx_usb_pro)
        return configs

    def _notify_enttec_for_port(self, port: str, action: str, *args: object) -> None:
        """Notify Enttec events for all universes sharing this port."""
        if not self.notify_enttec:
            return
        for c in self._map:
            if not self._no_transmit and Protocol.DMX_USB_PRO in c.protocols:
                if resolve_port(c.dmx_usb_pro.port) == port:
                    self.notify_enttec(c.universe_id, action, *args)  # pylint: disable=not-callable

    def _reload_dmx_usb_pro(
        self, uid: int, config: UniverseConfig
    ) -> DmxUsbProManager | None:
        """Stop old DmxUsbProManagers no longer needed, and get/create manager for
        config.
        """
        # Clean up managers that are no longer needed by ANY universe
        needed_ports = set()
        for c in self._map:
            if not self._no_transmit and Protocol.DMX_USB_PRO in c.protocols:
                needed_ports.add(resolve_port(c.dmx_usb_pro.port))

        for port in list(self._dmx_usb_pro_managers.keys()):
            if port not in needed_ports:
                self._dmx_usb_pro_managers.pop(port).stop()

        dmx_usb_pro_manager = None
        if not self._no_transmit and Protocol.DMX_USB_PRO in config.protocols:
            port = resolve_port(config.dmx_usb_pro.port)
            if port not in self._dmx_usb_pro_managers:
                dmx_usb_pro_manager = DmxUsbProManager(
                    port=port,
                    loop=self._network_thread.loop,
                    configs_provider=lambda p=port: self._get_dmx_usb_pro_configs(p),
                )
                dmx_usb_pro_manager.notify = lambda action, *args, p=port: (
                    self._notify_enttec_for_port(p, action, *args)
                )
                self._dmx_usb_pro_managers[port] = dmx_usb_pro_manager
                if self.is_running:
                    dmx_usb_pro_manager.start()
            else:
                dmx_usb_pro_manager = self._dmx_usb_pro_managers[port]
                if dmx_usb_pro_manager.is_connected and self.notify_enttec:
                    self.notify_enttec(uid, "connect", port)  # pylint: disable=not-callable
        return dmx_usb_pro_manager

    def _reload_artnet(self, uid: int, config: UniverseConfig) -> None:
        """Update Art-Net manager configuration for a universe reload."""
        self._artnet_manager.universes = [
            c.universe_id for c in self._map if Protocol.ARTNET in c.protocols
        ]
        self._artnet_manager.listeners.universes = self._artnet_manager.universes
        self._artnet_manager.discovery.universes = self._artnet_manager.universes
        self._artnet_manager.discovery.artpollreply = ArtPollReply(
            self._artnet_manager.universes
        )
        if Protocol.ARTNET in config.protocols:
            if uid not in self._artnet_manager.senders:
                self._artnet_manager.senders[uid] = ArtNetSenderClass(
                    uid, self._artnet_manager._notify_forwarder
                )
            if self.is_running:
                self._artnet_manager.start()
        else:
            self._artnet_manager.senders.pop(uid, None)
            self._artnet_rx.pop(uid, None)
            if self.is_running and not self._artnet_manager.universes:
                self._artnet_manager.stop()
        self._artnet_manager._notify_forwarder("devices-changed")

    def _reload_sacn(self, uid: int, config: UniverseConfig) -> None:
        """Update sACN manager configuration for a universe reload."""
        old_universes = list(self._sacn_manager.universes)
        self._sacn_manager.universes = [
            c.universe_id for c in self._map if Protocol.SACN in c.protocols
        ]
        if Protocol.SACN in config.protocols:
            if uid not in old_universes:
                self._sacn_manager.network.join_multicast(uid)
            if uid not in self._sacn_manager.mergers:
                self._sacn_manager.mergers[uid] = SacnMerger(
                    universe=uid,
                    callback=self._sacn_manager._handle_incoming_dmx,
                )
            if not self._no_transmit:
                if uid not in self._sacn_manager.senders:
                    self._sacn_manager.senders[uid] = SACNSender(
                        universe=uid, multicast=True, cid=self._sacn_manager._cid
                    )
            sync_addr = config.sacn.sync_address
            if sync_addr > 0:
                self._sacn_manager.network.join_multicast(sync_addr)
            if self.is_running:
                self._sacn_manager.start()
        else:
            if uid in old_universes:
                self._sacn_manager.network.leave_multicast(uid)
            self._sacn_manager.mergers.pop(uid, None)
            self._sacn_rx.pop(uid, None)
            if uid in self._sacn_manager.senders:
                self._sacn_manager.senders.pop(uid).close()
            if self.is_running and not self._sacn_manager.universes:
                self._sacn_manager.stop()

    def reload_universe(self, uid: int) -> None:
        """
        Rebuild the senders for a universe from its current UniverseConfig.
        Useful when the user changes the protocol settings at runtime.
        """
        config = self._map[uid]
        dest_ip = "127.0.0.1" if self._loopback else "255.255.255.255"
        sacn_multicast = not self._loopback

        dmx_usb_pro_manager = self._reload_dmx_usb_pro(uid, config)

        new_senders = (
            []
            if self._no_transmit
            else _build_senders(
                config,
                self._artnet_manager,
                dest_ip=dest_ip,
                sacn_multicast=sacn_multicast,
                dmx_usb_pro_manager=dmx_usb_pro_manager,
                sacn_cid=self._sacn_manager._cid,
            )
        )
        with self._lock:
            self._get_slot(uid).senders = new_senders

        self._reload_artnet(uid, config)
        self._reload_sacn(uid, config)

    def add_universe(
        self, uid: int, config: UniverseConfig | None = None
    ) -> DMXUniverse:
        """Add a universe dynamically at runtime under lock.

        Args:
            uid: Universe identifier.
            config: Optional existing configuration. If None, created in universe_map.

        Returns:
            The DMXUniverse instance.
        """
        with self._lock:
            if uid in self._slots:
                return self._slots[uid].universe

            if config is not None or uid not in self._map:
                cfg = self._map.add_universe(uid, config)
            else:
                cfg = self._map[uid]

            dest_ip = "127.0.0.1" if self._loopback else "255.255.255.255"
            sacn_multicast = not self._loopback

            dmx_usb_pro_manager = self._reload_dmx_usb_pro(uid, cfg)

            senders = (
                []
                if self._no_transmit
                else _build_senders(
                    cfg,
                    self._artnet_manager,
                    dest_ip=dest_ip,
                    sacn_multicast=sacn_multicast,
                    dmx_usb_pro_manager=dmx_usb_pro_manager,
                    sacn_cid=self._sacn_manager._cid,
                )
            )

            slot = _RuntimeSlot(universe=DMXUniverse(uid), senders=senders)
            self._slots[uid] = slot

            self._reload_artnet(uid, cfg)
            self._reload_sacn(uid, cfg)

            return slot.universe

    def remove_universe(self, uid: int) -> None:
        """Remove a universe dynamically at runtime under lock.

        Args:
            uid: Universe identifier.
        """
        with self._lock:
            if uid not in self._slots:
                return

            self.blackout(uid)
            if uid in self._map:
                self._map.remove_universe(uid)
            empty_cfg = UniverseConfig(uid)
            self._reload_artnet(uid, empty_cfg)
            self._reload_sacn(uid, empty_cfg)
            self._reload_dmx_usb_pro(uid, empty_cfg)
            self._artnet_rx.pop(uid, None)
            self._sacn_rx.pop(uid, None)

            del self._slots[uid]

            if self._zmq_pub is not None:
                metadata = {
                    "hz": self.effective_hz,
                    "frames": self.frame_count,
                    "protocols": [],
                    "deleted": True,
                    "active_universes": list(self._slots.keys()),
                }
                meta_bytes = json.dumps(metadata).encode("utf-8")
                topic = f"universe:{uid}".encode("ascii")
                self._zmq_pub.send_multipart([topic, meta_bytes, b""])

    def sync_universe_map(self, universe_map: UniverseMap) -> None:
        """Synchronize runtime slots and protocol managers with a UniverseMap."""
        with self._lock:
            self._map = universe_map
            self._sacn_manager.universe_map = universe_map
            current_uids = set(self._slots.keys())
            target_uids = set(universe_map.keys())

            for uid in current_uids - target_uids:
                self.remove_universe(uid)

            for uid in target_uids - current_uids:
                self.add_universe(uid, universe_map[uid])

            for uid in current_uids & target_uids:
                self.reload_universe(uid)

    def blackout(self, uid: int) -> None:
        """Zero all channels of a universe immediately."""
        self._get_slot(uid).universe.blackout()

    def set_channels(self, uid: int, channels: dict[int, int]) -> None:
        """Write a dict of {channel: value} to a universe."""
        self._get_slot(uid).universe.set_channels(channels)

    def snapshot_universe(self, uid: int) -> np.ndarray:
        """Return a copy of the 512-byte DMX buffer for universe *uid*."""
        return self._get_slot(uid).universe.snapshot()

    def apply_universe_frame(self, uid: int, frame: np.ndarray) -> None:
        """Bulk-copy a 512-element numpy array into universe *uid*."""
        self._get_slot(uid).universe.apply_array(frame)

    def get_output_level(self, uid: int, output: int) -> int:
        """Return the current DMX level (0-255) of 1-indexed *output* (1..512)."""
        return self._get_slot(uid).universe[output - 1]

    def set_output_level(self, uid: int, output: int, level: int) -> None:
        """Set the DMX level (0-255) of 1-indexed *output* (1..512)."""
        self._get_slot(uid).universe[output - 1] = level

    def _htp_write(self, uid: int, source_id: int, channels: dict[int, int]) -> None:
        """
        Write channels for a source via the HTP merger.
        Raises RuntimeError if no HTPMerger is attached to this universe.
        """
        slot = self._get_slot(uid)
        if slot.htp_merger is None:
            raise RuntimeError(
                f"Universe {uid} has no HTPMerger."
                f" Call add_htp_merger({uid}, ...) first."
            )
        slot.htp_merger.write(source_id, channels)
        slot.htp_merger.get_output(out=slot.universe.array)

    def _ltp_write(self, uid: int, source_id: int, channels: dict[int, int]) -> None:
        """
        Write channels for a source via the LTP merger.
        Raises RuntimeError if no LTPMerger is attached to this universe.
        """
        slot = self._get_slot(uid)
        if slot.ltp_merger is None:
            raise RuntimeError(
                f"Universe {uid} has no LTPMerger."
                f" Call add_ltp_merger({uid}, ...) first."
            )
        slot.ltp_merger.write(source_id, channels)
        slot.ltp_merger.get_output(out=slot.universe.array)

    @property
    def frame_count(self) -> int:
        """Total frames sent since start."""
        return self._loop.frame_count

    @property
    def effective_hz(self) -> float:
        """Average output frequency since start."""
        return self._loop.effective_hz

    def _send_all(self) -> None:
        """Called by DMXLoop on every tick. Dispatches to senders."""
        # pylint: disable=too-many-locals
        with self._lock:
            active_sync_addresses = set()
            artnet_sync_needed = False

            for slot in self._slots.values():
                for sender in slot.senders:
                    try:
                        sender.send(slot.universe)
                        is_sacn = isinstance(sender, SACNSender)
                        is_artnet = isinstance(sender, ArtNetSender)
                        if is_sacn and getattr(sender, "_sync_address", 0) > 0:
                            active_sync_addresses.add(sender._sync_address)
                        elif is_artnet and getattr(sender, "_sync_active", False):
                            artnet_sync_needed = True
                    except OSError:
                        pass

            # Send a synchronization packet for each active sync address
            if active_sync_addresses and self._sacn_manager is not None:
                for sync_addr in active_sync_addresses:
                    self._sacn_manager.send_sync(sync_addr)

            # Send an ArtSync packet if active
            if artnet_sync_needed and self._artnet_manager is not None:
                self._artnet_manager.send_sync()

            # ZeroMQ Monitoring Publisher
            if self._zmq_pub is None:
                return
            now = time.monotonic()
            if now - self._last_monitor_time < self._monitor_interval:
                return
            self._last_monitor_time = now
            patch_version = (
                self._patch_server.version if self._patch_server is not None else None
            )
            virtual_uids = list(self._virtual_frames.keys())
            for uid, slot in self._slots.items():
                protocols = []
                if uid in self._map:
                    config = self._map[uid]
                    for p in config.protocols:
                        if p.name == "ARTNET":
                            name = "Art-Net"
                            if config.artnet.sync_active:
                                name += " [bold yellow](Sync)[/bold yellow]"
                            protocols.append(name)
                        elif p.name == "SACN":
                            name = "sACN"
                            if config.sacn.sync_address > 0:
                                name += " [bold yellow](Sync)[/bold yellow]"
                            protocols.append(name)
                        else:
                            protocols.append(p.name)
                metadata = {
                    "hz": self.effective_hz,
                    "frames": self.frame_count,
                    "protocols": protocols,
                    "active_universes": list(self._slots.keys()),
                    "virtual_universes": virtual_uids,
                }
                if patch_version is not None:
                    metadata["patch_version"] = patch_version
                meta_bytes = json.dumps(metadata).encode("utf-8")
                topic = f"universe:{uid}".encode("ascii")
                # Multipart: [Topic, Metadata JSON, Raw DMX Bytes]
                self._zmq_pub.send_multipart(
                    [topic, meta_bytes, slot.universe.array.tobytes()]
                )

            if self._virtual_frames:
                v_meta: dict[str, Any] = {
                    "hz": self.effective_hz,
                    "frames": self.frame_count,
                    "protocols": [],
                    "active_universes": list(self._slots.keys()),
                    "virtual_universes": virtual_uids,
                }
                if patch_version is not None:
                    v_meta["patch_version"] = patch_version
                v_meta_bytes = json.dumps(v_meta).encode("utf-8")
                for v_uid, v_arr in self._virtual_frames.items():
                    v_topic = f"viz_universe:{v_uid}".encode("ascii")
                    self._zmq_pub.send_multipart(
                        [v_topic, v_meta_bytes, v_arr.tobytes()]
                    )

    def _get_slot(self, uid: int) -> _RuntimeSlot:
        if uid not in self._slots:
            raise KeyError(f"Universe {uid} is not registered in this CoreEngine.")
        return self._slots[uid]

    def _handle_dmx_received(
        self, universe_id: int, data: list[int], source_cache: dict[int, np.ndarray]
    ) -> None:
        """Store incoming DMX-In frame, HTP-merge network sources, and notify."""
        if self._no_listen:
            return
        try:
            slot = self._get_slot(universe_id)
        except KeyError:
            return

        arr = np.zeros(512, dtype=np.uint8)
        raw = np.asarray(data[:512], dtype=np.uint8)
        arr[: len(raw)] = raw

        with self._lock:
            source_cache[universe_id] = arr
            artnet_arr = self._artnet_rx.get(universe_id)
            sacn_arr = self._sacn_rx.get(universe_id)
            if artnet_arr is not None and sacn_arr is not None:
                merged_rx = np.maximum(artnet_arr, sacn_arr)
            else:
                merged_rx = arr.copy()
            slot.universe.apply_array(merged_rx)
            callback = self.notify_dmx_in

        if callback is not None:
            callback(universe_id, merged_rx.tolist())

    def _on_artnet_dmx_received(self, universe_id: int, data: list[int]) -> None:
        """Callback when an external ArtDmx packet is received."""
        self._handle_dmx_received(universe_id, data, self._artnet_rx)

    def _on_sacn_dmx_received(self, universe_id: int, data: list[int]) -> None:
        """Callback when an external sACN packet is received."""
        self._handle_dmx_received(universe_id, data, self._sacn_rx)
