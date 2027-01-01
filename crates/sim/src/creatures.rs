//! The kinds of bodies there are. To make another one, describe it here and give it to
//! `World::add_npc`: walking, getting hurt and drawing all follow from the description.
//! Placeholders.

use std::f32::consts::FRAC_PI_2;

use glam::{Vec2, Vec3, vec2, vec3};

use crate::Senses;
use crate::body::{BodyPlan, Bone, Climbing, Crouch, PartPlan, Posture, Role, Stance};

/// Every kind there is.
pub const ALL: [fn() -> BodyPlan; 2] = [human, spider];

fn bones<const N: usize>(bones: [(f32, f32, f32); N]) -> Vec<Bone> {
    bones.map(|(length, x, y)| Bone { length, width: vec2(x, y) }).to_vec()
}

fn rigid(
    name: &str,
    parent: Option<usize>,
    [joint, tip]: [Vec3; 2],
    width: Vec2,
    health: f32,
) -> PartPlan {
    PartPlan {
        name: name.into(),
        kind: name.into(),
        parent,
        role: Role::Rigid,
        joint,
        tip,
        bones: vec![Bone { length: joint.distance(tip), width }],
        bend: Vec3::ZERO,
        end: Vec3::ZERO,
        group: 0,
        health,
        armour: 0.0,
        vital: true,
    }
}

pub fn human() -> BodyPlan {
    const TORSO: usize = 0;
    let mut parts = vec![
        rigid("torso", None, [vec3(0.0, 0.0, 0.82), vec3(0.0, 0.0, 1.34)], vec2(0.2, 0.34), 100.0),
        rigid(
            "head",
            Some(TORSO),
            [vec3(0.0, 0.0, 1.36), vec3(0.0, 0.0, 1.62)],
            vec2(0.22, 0.2),
            40.0,
        ),
    ];
    for (side, y, group) in [("left", 1.0, 0), ("right", -1.0, 1)] {
        parts.push(PartPlan {
            name: format!("{side} arm"),
            kind: "arm".into(),
            parent: Some(TORSO),
            role: Role::Arm,
            joint: vec3(0.0, 0.23 * y, 1.28),
            tip: vec3(0.05, 0.27 * y, 0.76),
            bones: bones([(0.28, 0.1, 0.1), (0.28, 0.085, 0.085)]),
            bend: vec3(-1.0, 0.4 * y, -0.3),
            end: vec3(0.1, 0.07, 0.1),
            group,
            health: 40.0,
            armour: 0.0,
            vital: false,
        });
    }
    for (side, y, group) in [("left", 1.0, 0), ("right", -1.0, 1)] {
        parts.push(PartPlan {
            name: format!("{side} leg"),
            kind: "leg".into(),
            parent: Some(TORSO),
            role: Role::Leg,
            joint: vec3(0.0, 0.1 * y, 0.84),
            tip: vec3(0.0, 0.12 * y, 0.04),
            bones: bones([(0.42, 0.15, 0.14), (0.42, 0.11, 0.11)]),
            bend: Vec3::X,
            end: vec3(0.24, 0.11, 0.08),
            group,
            health: 50.0,
            armour: 0.0,
            vital: false,
        });
    }
    let walk = Stance {
        legs: 2,
        limbs: Role::Leg,
        posture: Posture { height: 0.8, pitch: 0.06 },
        speed: 1.0,
        jump: 1.0,
        step_time: 0.23,
        stride: 0.42,
        lift: 0.16,
        hop: 0.04,
        lean: 0.05,
        push: 0.3,
        slack: 0.14,
    };
    BodyPlan {
        name: "human".into(),
        parts,
        stances: vec![
            walk,
            Stance {
                legs: 1,
                posture: Posture { height: 0.8, pitch: 0.16 },
                speed: 0.55,
                jump: 0.75,
                step_time: 0.26,
                stride: 0.3,
                hop: 0.17,
                ..walk
            },
            Stance {
                legs: 0,
                limbs: Role::Arm,
                posture: Posture { height: 0.13, pitch: 1.35 },
                speed: 0.25,
                jump: 0.0,
                step_time: 0.35,
                stride: 0.45,
                lift: 0.12,
                hop: 0.0,
                lean: 0.0,
                ..walk
            },
        ],
        crouch: Crouch { height: 0.6, speed: 0.5, pitch: 0.35 },
        dead: Posture { height: 0.12, pitch: -FRAC_PI_2 },
        speed: 4.0,
        accel: 30.0,
        twist: 1.2,
        prone: Posture { height: 0.13, pitch: 1.45 },
        rise_time: 0.75,
        lunge: 5.0,
        jump: 3.3,
        climbing: Climbing { speed: 1.2, posture: Posture { height: 0.82, pitch: 0.0 } },
        senses: Senses { sight: 16.0, cone: 0.9, hearing: 1.0 },
    }
}

pub fn spider() -> BodyPlan {
    const THORAX: usize = 0;
    let mut parts = vec![
        rigid(
            "thorax",
            None,
            [vec3(-0.18, 0.0, 0.42), vec3(0.22, 0.0, 0.42)],
            vec2(0.18, 0.32),
            80.0,
        ),
        rigid(
            "head",
            Some(THORAX),
            [vec3(0.22, 0.0, 0.42), vec3(0.44, 0.0, 0.38)],
            vec2(0.18, 0.22),
            30.0,
        ),
        rigid(
            "abdomen",
            Some(THORAX),
            [vec3(-0.2, 0.0, 0.46), vec3(-0.75, 0.0, 0.58)],
            vec2(0.34, 0.42),
            60.0,
        ),
    ];
    // Its shell.
    parts.iter_mut().for_each(|part| part.armour = 3.0);
    for (side, y) in [("left", 1.0), ("right", -1.0)] {
        for (i, degrees) in [30.0_f32, 62.0, 94.0, 124.0].into_iter().enumerate() {
            let out = Vec2::from_angle(degrees.to_radians()) * vec2(1.0, y);
            parts.push(PartPlan {
                name: format!("{side} leg {}", i + 1),
                kind: "leg".into(),
                parent: Some(THORAX),
                role: Role::Leg,
                joint: (out * 0.16).extend(0.42),
                tip: (out * 0.85).extend(0.02),
                bones: bones([(0.42, 0.075, 0.075), (0.62, 0.05, 0.05)]),
                bend: Vec3::Z,
                end: Vec3::ZERO,
                // Neighbours, and opposite legs, take turns.
                group: (i as u8 + u8::from(y > 0.0)) % 2,
                health: 20.0,
                armour: 2.0,
                vital: false,
            });
        }
    }
    let walk = Stance {
        legs: 6,
        limbs: Role::Leg,
        posture: Posture { height: 0.42, pitch: 0.0 },
        speed: 1.0,
        jump: 1.0,
        step_time: 0.14,
        stride: 0.45,
        lift: 0.14,
        hop: 0.0,
        lean: 0.0,
        push: 0.0,
        slack: 0.16,
    };
    BodyPlan {
        name: "spider".into(),
        parts,
        stances: vec![
            walk,
            Stance {
                legs: 3,
                posture: Posture { height: 0.34, pitch: 0.0 },
                speed: 0.6,
                step_time: 0.2,
                ..walk
            },
            Stance {
                legs: 0,
                posture: Posture { height: 0.16, pitch: 0.0 },
                speed: 0.2,
                jump: 0.0,
                step_time: 0.3,
                stride: 0.3,
                ..walk
            },
        ],
        crouch: Crouch { height: 0.5, speed: 0.6, pitch: 0.0 },
        dead: Posture { height: 0.14, pitch: 0.0 },
        speed: 2.4,
        accel: 30.0,
        twist: 0.0,
        prone: Posture { height: 0.14, pitch: 0.0 },
        rise_time: 0.6,
        lunge: 4.0,
        jump: 3.0,
        // Flat on the wall, head up.
        climbing: Climbing { speed: 1.8, posture: Posture { height: 0.75, pitch: -FRAC_PI_2 } },
        senses: Senses { sight: 9.0, cone: 1.9, hearing: 1.3 },
    }
}
