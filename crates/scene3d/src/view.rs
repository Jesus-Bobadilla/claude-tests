//! Cameras and the way between the scene and the pixels.
use crate::model::Aabb;
use glam::{Mat4, Quat, Vec2, Vec3, Vec4};
use ve_core::{NodeId, Project, Scene3D, Time};
use ve_gpu::GpuImage;

/// A camera that does not belong to the scene, such as the one of the editor.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ViewCamera {
    /// Looks along its -Z. Must have no scale.
    pub cam_to_world: Mat4,
    /// Vertical, degrees.
    pub fov: f32,
    pub near: f32,
    pub far: f32,
}

/// Help drawn over the picture while editing. Never part of an export.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct EditorOverlay {
    pub grid: bool,
    /// Gets an outline, with everything under it.
    pub selected: Option<NodeId>,
    /// Camera frustums, light icons and the border of shadow catchers.
    pub show_helpers: bool,
}

/// One picture of a scene.
#[derive(Clone, Copy)]
pub struct SceneView<'a> {
    pub project: &'a Project,
    pub scene: &'a Scene3D,
    pub time: Time,
    /// Pixels.
    pub size: (u32, u32),
    /// Instead of the scene's own camera.
    pub camera: Option<ViewCamera>,
    /// Drawn behind and stretched to fill the frame. Not seen when the scene has an opaque background.
    pub backdrop: Option<&'a GpuImage>,
    pub editor: Option<EditorOverlay>,
}

impl<'a> SceneView<'a> {
    /// The scene through its own camera on a transparent background, as in a clip.
    pub fn new(project: &'a Project, scene: &'a Scene3D, time: Time, size: (u32, u32)) -> Self {
        Self { project, scene, time, size, camera: None, backdrop: None, editor: None }
    }
    /// Camera really used. A scene without one is seen from a fixed place.
    pub fn resolved_camera(&self) -> ViewCamera {
        let c = self.camera.or_else(|| {
            self.scene.active_camera(self.time).map(|(m, c)| ViewCamera {
                cam_to_world: m,
                fov: c.fov.at(self.time),
                near: c.near,
                far: c.far,
            })
        });
        let mut c = c.unwrap_or(ViewCamera {
            cam_to_world: Mat4::from_rotation_translation(
                Quat::from_rotation_x(-0.2),
                Vec3::new(0.0, 1.0, 4.0),
            ),
            fov: 40.0,
            near: 0.05,
            far: 200.0,
        });
        c.fov = c.fov.clamp(0.5, 175.0);
        c.near = c.near.max(1e-4);
        c.far = c.far.max(c.near * 1.01);
        c
    }
    pub(crate) fn view_proj(&self) -> Mat4 {
        let c = self.resolved_camera();
        perspective(c.fov, self.size.0.max(1) as f32 / self.size.1.max(1) as f32, c.near, c.far)
            * c.cam_to_world.inverse()
    }
}

/// Depth goes from 1 at `near` to 0 at `far`, which keeps precision far away.
fn perspective(fov: f32, aspect: f32, near: f32, far: f32) -> Mat4 {
    let f = 1.0 / (fov.to_radians() * 0.5).tan();
    let a = near / (far - near);
    Mat4::from_cols(
        Vec4::new(f / aspect, 0.0, 0.0, 0.0),
        Vec4::new(0.0, f, 0.0, 0.0),
        Vec4::new(0.0, 0.0, a, -1.0),
        Vec4::new(0.0, 0.0, a * far, 0.0),
    )
}

/// Where a point is drawn, in pixels from the top left corner. `None` behind the camera.
pub fn world_to_pixel(view: &SceneView, p: Vec3) -> Option<Vec2> {
    let c = view.view_proj() * p.extend(1.0);
    (c.w > 1e-6).then(|| {
        Vec2::new((c.x / c.w * 0.5 + 0.5) * view.size.0 as f32, (0.5 - c.y / c.w * 0.5) * view.size.1 as f32)
    })
}

/// Origin and unit direction of what is seen at a pixel.
pub fn pixel_ray(view: &SceneView, pixel: Vec2) -> (Vec3, Vec3) {
    let c = view.resolved_camera();
    let t = (c.fov.to_radians() * 0.5).tan();
    let (w, h) = (view.size.0.max(1) as f32, view.size.1.max(1) as f32);
    let d = Vec3::new((pixel.x / w * 2.0 - 1.0) * t * w / h, (1.0 - pixel.y / h * 2.0) * t, -1.0);
    (c.cam_to_world.w_axis.truncate(), c.cam_to_world.transform_vector3(d).normalize())
}

/// Camera of the editor: turns around a point.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OrbitCamera {
    pub target: Vec3,
    pub distance: f32,
    /// Degrees. 0 looks from +Z.
    pub yaw: f32,
    /// Degrees, positive from above.
    pub pitch: f32,
    /// Vertical, degrees.
    pub fov: f32,
}
impl Default for OrbitCamera {
    fn default() -> Self {
        Self { target: Vec3::ZERO, distance: 5.0, yaw: 30.0, pitch: 20.0, fov: 40.0 }
    }
}
impl OrbitCamera {
    fn rotation(&self) -> Quat {
        Quat::from_rotation_y(self.yaw.to_radians()) * Quat::from_rotation_x(-self.pitch.to_radians())
    }
    /// Mouse movement in pixels.
    pub fn orbit(&mut self, delta: Vec2) {
        self.yaw = (self.yaw - delta.x * 0.35).rem_euclid(360.0);
        self.pitch = (self.pitch + delta.y * 0.35).clamp(-89.9, 89.9);
    }
    /// Mouse movement in pixels: what is at the target follows the mouse.
    pub fn pan(&mut self, delta: Vec2, view_height: f32) {
        let k = 2.0 * self.distance * (self.fov.to_radians() * 0.5).tan() / view_height.max(1.0);
        self.target += self.rotation() * Vec3::new(-delta.x, delta.y, 0.0) * k;
    }
    /// Wheel steps, positive to get closer.
    pub fn zoom(&mut self, steps: f32) {
        self.distance = (self.distance * 0.88f32.powf(steps)).clamp(0.01, 10_000.0);
    }
    /// Show a whole box, from the same side.
    pub fn frame(&mut self, b: Aabb) {
        if b.is_empty() {
            return;
        }
        self.target = b.center();
        self.distance =
            (b.size().length() * 0.5 / (self.fov.to_radians() * 0.5).sin() * 1.1).clamp(0.05, 10_000.0);
    }
    /// To put in [`SceneView::camera`].
    pub fn to_view(&self) -> ViewCamera {
        let r = self.rotation();
        ViewCamera {
            cam_to_world: Mat4::from_rotation_translation(r, self.target + r * Vec3::Z * self.distance),
            fov: self.fov,
            near: self.distance * 0.01,
            far: self.distance * 100.0 + 200.0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pixels_and_rays_agree() {
        let (p, s) = (Project::default(), Scene3D::new("x"));
        let mut v = SceneView::new(&p, &s, Time::ZERO, (640, 360));
        v.camera = Some(
            OrbitCamera { target: Vec3::new(1.0, 2.0, 3.0), yaw: 200.0, pitch: -35.0, ..Default::default() }
                .to_view(),
        );
        for q in [Vec2::ZERO, Vec2::new(320.0, 180.0), Vec2::new(600.5, 20.25)] {
            let (o, d) = pixel_ray(&v, q);
            for t in [0.5, 7.0, 300.0] {
                assert!((world_to_pixel(&v, o + d * t).unwrap() - q).length() < 0.02);
            }
            assert!(world_to_pixel(&v, o - d).is_none());
        }
        // The target is in the middle, and something above it is higher in the picture.
        assert!(
            (world_to_pixel(&v, Vec3::new(1.0, 2.0, 3.0)).unwrap() - Vec2::new(320.0, 180.0)).length() < 0.02
        );
        assert!(world_to_pixel(&v, Vec3::new(1.0, 2.5, 3.0)).unwrap().y < 180.0);
    }
    #[test]
    fn pan_follows_the_mouse_and_frame_fits() {
        let (p, s) = (Project::default(), Scene3D::new("x"));
        let mut c = OrbitCamera::default();
        let size = (800, 600);
        let at = |c: &OrbitCamera, q| {
            let mut v = SceneView::new(&p, &s, Time::ZERO, size);
            v.camera = Some(c.to_view());
            world_to_pixel(&v, q).unwrap()
        };
        c.pan(Vec2::new(40.0, -25.0), 600.0);
        assert!((at(&c, Vec3::ZERO) - Vec2::new(440.0, 275.0)).length() < 1.0);
        let b = Aabb { min: Vec3::new(5.0, 0.0, 0.0), max: Vec3::new(9.0, 1.0, 2.0) };
        c.frame(b);
        for k in b.corners() {
            let q = at(&c, k);
            assert!(q.x > 0.0 && q.x < 800.0 && q.y > 0.0 && q.y < 600.0, "{q}");
        }
    }
}
