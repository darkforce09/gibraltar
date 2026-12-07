bl_info = {
    "name": "Arma 3 Eden Camera Navigation",
    "author": "Gibraltar Map Pipeline",
    "version": (1, 0, 0),
    "blender": (5, 0, 0),
    "location": "3D Viewport > Sidebar (N) > Eden Nav | Shift + ~",
    "description": "Arma 3 Eden Editor planar WASD + Q/Z vertical + RMB free-look + Reforger scroll-wheel speed camera navigation.",
    "category": "3D View",
}

import math
import time

import bpy
from mathutils import Vector

MAX_PITCH_RAD = math.radians(89.0)
MIN_SPEED = 2.0
MAX_SPEED = 2500.0


def compute_planar_axes(yaw: float) -> tuple[Vector, Vector]:
    """Return unit XY-plane forward and right vectors for a given world yaw."""
    flat_forward = Vector((math.cos(yaw), math.sin(yaw), 0.0))
    flat_right = Vector((math.sin(yaw), -math.cos(yaw), 0.0))
    return flat_forward, flat_right


def extract_yaw_pitch(rot_quat) -> tuple[float, float]:
    """Extract world yaw (around +Z) and pitch ([-89, +89] deg) from a RegionView3D quaternion."""
    fwd = rot_quat @ Vector((0.0, 0.0, -1.0))
    horiz = math.hypot(fwd.x, fwd.y)
    pitch = math.atan2(fwd.z, horiz)
    pitch = max(-MAX_PITCH_RAD, min(MAX_PITCH_RAD, pitch))
    if horiz > 1e-4:
        yaw = math.atan2(fwd.y, fwd.x)
    else:
        up = rot_quat @ Vector((0.0, 1.0, 0.0))
        yaw = math.atan2(up.y, up.x)
    return yaw, pitch


def build_view_quaternion(yaw: float, pitch: float):
    """Build a zero-roll Blender RegionView3D quaternion from yaw and pitch."""
    pitch = max(-MAX_PITCH_RAD, min(MAX_PITCH_RAD, pitch))
    cp = math.cos(pitch)
    fwd_3d = Vector((cp * math.cos(yaw), cp * math.sin(yaw), math.sin(pitch)))
    return fwd_3d.to_track_quat("-Z", "Y")


class EdenNavProperties(bpy.types.PropertyGroup):
    base_speed: bpy.props.FloatProperty(
        name="Speed (m/s)",
        description="Base camera movement speed in metres per second (adjust with Mouse Wheel in Eden mode)",
        default=80.0,
        min=MIN_SPEED,
        max=MAX_SPEED,
        soft_min=5.0,
        soft_max=1000.0,
        step=500,
        precision=1,
    )
    boost_multiplier: bpy.props.FloatProperty(
        name="Shift Boost",
        description="Speed multiplier while holding Shift",
        default=4.0,
        min=1.5,
        max=20.0,
        precision=1,
    )
    slow_multiplier: bpy.props.FloatProperty(
        name="Alt Slow",
        description="Speed multiplier while holding Alt",
        default=0.2,
        min=0.02,
        max=0.9,
        precision=2,
    )
    mouse_sensitivity: bpy.props.FloatProperty(
        name="Look Sensitivity",
        description="RMB mouse-look sensitivity",
        default=0.0035,
        min=0.0005,
        max=0.02,
        step=0.05,
        precision=4,
    )
    invert_y: bpy.props.BoolProperty(
        name="Invert Y",
        description="Invert vertical mouse-look",
        default=False,
    )


class VIEW3D_OT_eden_camera_nav(bpy.types.Operator):
    """Arma 3 Eden Editor camera navigation (planar WASD, Q up, Z down, RMB look, Wheel speed)"""

    bl_idname = "view3d.eden_camera_nav"
    bl_label = "Eden Camera Navigation"
    bl_options = {"REGISTER"}

    _timer = None
    _keys: set[str]
    _rmb_held: bool = False
    _shift_held: bool = False
    _alt_held: bool = False
    _last_mouse: tuple[int, int] = (0, 0)
    _last_time: float = 0.0
    _eye: Vector
    _yaw: float = 0.0
    _pitch: float = 0.0
    _pivot_dist: float = 20.0

    @classmethod
    def poll(cls, context):
        return context.area is not None and context.area.type == "VIEW_3D"

    def _update_header(self, context):
        props = context.scene.eden_nav_props
        spd = props.base_speed
        mult_tag = ""
        if self._shift_held:
            spd *= props.boost_multiplier
            mult_tag = " [BOOST]"
        elif self._alt_held:
            spd *= props.slow_multiplier
            mult_tag = " [SLOW]"
        context.area.header_text_set(
            f"EDEN NAV | Speed: {spd:.1f} m/s{mult_tag} | "
            "WASD: Move XY | Q/Z: Up/Down | RMB: Look | Wheel: Speed | Shift/Alt: Fast/Slow | Esc/Tab: Exit"
        )

    def _apply_camera(self, context):
        r3d = context.region_data
        rot = build_view_quaternion(self._yaw, self._pitch)
        r3d.view_rotation = rot
        r3d.view_distance = self._pivot_dist
        r3d.view_location = self._eye - (rot @ Vector((0.0, 0.0, self._pivot_dist)))

    def _finish(self, context):
        if self._timer is not None:
            context.window_manager.event_timer_remove(self._timer)
            self._timer = None
        if context.area:
            context.area.header_text_set(None)
            context.area.tag_redraw()
        return {"FINISHED"}

    def invoke(self, context, event):
        r3d = context.region_data
        if r3d is None:
            return {"CANCELLED"}

        # Ensure perspective view for FPS / Eden navigation
        if r3d.view_perspective != "PERSP":
            r3d.view_perspective = "PERSP"

        # Compute exact current eye position so entering Eden mode never jumps
        self._eye = r3d.view_location + (r3d.view_rotation @ Vector((0.0, 0.0, r3d.view_distance)))
        self._yaw, self._pitch = extract_yaw_pitch(r3d.view_rotation)
        self._pivot_dist = max(5.0, min(100.0, float(r3d.view_distance)))

        self._keys = set()
        self._rmb_held = False
        self._shift_held = False
        self._alt_held = False
        self._last_mouse = (event.mouse_x, event.mouse_y)
        self._last_time = time.perf_counter()

        self._apply_camera(context)
        self._update_header(context)

        self._timer = context.window_manager.event_timer_add(1.0 / 60.0, window=context.window)
        context.window_manager.modal_handler_add(self)
        context.area.tag_redraw()
        return {"RUNNING_MODAL"}

    def modal(self, context, event):
        if context.area is None or context.region_data is None:
            return self._finish(context)

        props = context.scene.eden_nav_props

        # Exit triggers
        if event.type in {"ESC", "TAB"} and event.value == "PRESS":
            return self._finish(context)
        if event.type == "ACCENT_GRAVE" and event.shift and event.value == "PRESS":
            return self._finish(context)

        # Modifier tracking
        self._shift_held = bool(event.shift)
        self._alt_held = bool(event.alt)

        # Movement key tracking (WASD + Q/Z)
        if event.type in {"W", "A", "S", "D", "Q", "Z"}:
            if event.value == "PRESS":
                self._keys.add(event.type)
            elif event.value == "RELEASE":
                self._keys.discard(event.type)
            return {"RUNNING_MODAL"}

        # RMB Free-Look
        if event.type == "RIGHTMOUSE":
            if event.value == "PRESS":
                self._rmb_held = True
                self._last_mouse = (event.mouse_x, event.mouse_y)
            elif event.value == "RELEASE":
                self._rmb_held = False
            return {"RUNNING_MODAL"}

        if event.type == "MOUSEMOVE":
            if self._rmb_held:
                dx = event.mouse_x - self._last_mouse[0]
                dy = event.mouse_y - self._last_mouse[1]
                self._last_mouse = (event.mouse_x, event.mouse_y)
                sens = props.mouse_sensitivity
                self._yaw -= dx * sens
                y_sign = -1.0 if props.invert_y else 1.0
                self._pitch = max(-MAX_PITCH_RAD, min(MAX_PITCH_RAD, self._pitch + dy * sens * y_sign))
                self._apply_camera(context)
                context.area.tag_redraw()
            return {"RUNNING_MODAL"}

        # Reforger-style Mouse Wheel speed control
        if event.type == "WHEELUPMOUSE":
            props.base_speed = min(MAX_SPEED, props.base_speed * 1.25)
            self._update_header(context)
            return {"RUNNING_MODAL"}

        if event.type == "WHEELDOWNMOUSE":
            props.base_speed = max(MIN_SPEED, props.base_speed / 1.25)
            self._update_header(context)
            return {"RUNNING_MODAL"}

        # 60 Hz continuous movement step
        if event.type == "TIMER":
            now = time.perf_counter()
            dt = min(max(now - self._last_time, 0.0), 0.1)
            self._last_time = now

            if self._keys:
                flat_fwd, flat_right = compute_planar_axes(self._yaw)
                move = Vector((0.0, 0.0, 0.0))
                if "W" in self._keys:
                    move += flat_fwd
                if "S" in self._keys:
                    move -= flat_fwd
                if "D" in self._keys:
                    move += flat_right
                if "A" in self._keys:
                    move -= flat_right
                if "Q" in self._keys:
                    move.z += 1.0
                if "Z" in self._keys:
                    move.z -= 1.0

                if move.length_squared > 0.0:
                    move.normalize()
                    speed = props.base_speed
                    if self._shift_held:
                        speed *= props.boost_multiplier
                    elif self._alt_held:
                        speed *= props.slow_multiplier
                    self._eye += move * (speed * dt)
                    self._apply_camera(context)
                    context.area.tag_redraw()

            self._update_header(context)
            return {"RUNNING_MODAL"}

        return {"RUNNING_MODAL"}


class VIEW3D_PT_eden_nav_panel(bpy.types.Panel):
    bl_label = "Eden Camera Nav"
    bl_idname = "VIEW3D_PT_eden_nav_panel"
    bl_space_type = "VIEW_3D"
    bl_region_type = "UI"
    bl_category = "Eden Nav"

    def draw(self, context):
        layout = self.layout
        props = context.scene.eden_nav_props

        row = layout.row()
        row.scale_y = 1.4
        row.operator("view3d.eden_camera_nav", text="Start Eden Camera (Shift + ~)", icon="VIEW_CAMERA")

        col = layout.column(align=True)
        col.prop(props, "base_speed")
        col.prop(props, "boost_multiplier")
        col.prop(props, "slow_multiplier")
        col.prop(props, "mouse_sensitivity")
        col.prop(props, "invert_y")

        box = layout.box()
        bcol = box.column(align=True)
        bcol.label(text="Controls (Eden + Reforger):", icon="INFO")
        bcol.label(text="W / S / A / D : Move flat XY")
        bcol.label(text="Q / Z : Move Up / Down")
        bcol.label(text="Hold RMB : Free Look")
        bcol.label(text="Mouse Wheel : Adjust Speed")
        bcol.label(text="Shift / Alt : Boost / Slow")
        bcol.label(text="Esc / Tab : Exit to Blender")


_addon_keymaps: list[tuple] = []
_CLASSES = (
    EdenNavProperties,
    VIEW3D_OT_eden_camera_nav,
    VIEW3D_PT_eden_nav_panel,
)


def register():
    for cls in _CLASSES:
        bpy.utils.register_class(cls)
    bpy.types.Scene.eden_nav_props = bpy.props.PointerProperty(type=EdenNavProperties)

    wm = bpy.context.window_manager
    kc = wm.keyconfigs.addon if wm else None
    if kc is not None:
        km = kc.keymaps.new(name="3D View", space_type="VIEW_3D")
        kmi = km.keymap_items.new("view3d.eden_camera_nav", "ACCENT_GRAVE", "PRESS", shift=True)
        _addon_keymaps.append((km, kmi))


def unregister():
    for km, kmi in _addon_keymaps:
        km.keymap_items.remove(kmi)
    _addon_keymaps.clear()

    if hasattr(bpy.types.Scene, "eden_nav_props"):
        del bpy.types.Scene.eden_nav_props
    for cls in reversed(_CLASSES):
        bpy.utils.unregister_class(cls)


if __name__ == "__main__":
    register()
