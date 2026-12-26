// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from display.c. The Git history records each
// change and its date.
//
// Copyright (c) Dean Luick, with acknowledgements to Kevin Darcy and Dave
//     Cohrs, 1990.
// NetHack may be freely redistributed.  See license for details.

//! How a wall is drawn from the angles the hero has seen it from
//! (`wall_angle()`).
//! C: display.c

use super::{
    WM_C_INNER, WM_C_OUTER, WM_MASK, WM_T_BL, WM_T_BR, WM_T_LONG, WM_X_BL, WM_X_BLTR, WM_X_BR,
    WM_X_TL, WM_X_TLBR, WM_X_TR,
};
use crate::display::vision::{SV0, SV1, SV2, SV3, SV4, SV5, SV6, SV7};
use crate::dungeon::level::Terrain;
use nethack_data::tables::ids::*;

/// Rows `T_d`, `T_l`, `T_u`, `T_r`.
/// C: wall_matrix[][]
const WALL_MATRIX: [[u32; 5]; 4] = [
    [S_stone, S_tlcorn, S_trcorn, S_hwall, S_tdwall],
    [S_stone, S_trcorn, S_brcorn, S_vwall, S_tlwall],
    [S_stone, S_brcorn, S_blcorn, S_hwall, S_tuwall],
    [S_stone, S_blcorn, S_tlcorn, S_vwall, S_trwall],
];
const T_D: usize = 0;
const T_L: usize = 1;
const T_U: usize = 2;
const T_R: usize = 3;
const T_STONE: usize = 0;
const T_TLCORN: usize = 1;
const T_TRCORN: usize = 2;
const T_HWALL: usize = 3;
const T_TDWALL: usize = 4;

/// Rows `C_bl`, `C_tl`, `C_tr`, `C_br`.
/// C: cross_matrix[][]
const CROSS_MATRIX: [[u32; 6]; 4] = [
    [S_brcorn, S_blcorn, S_tlcorn, S_tuwall, S_trwall, S_crwall],
    [S_blcorn, S_tlcorn, S_trcorn, S_trwall, S_tdwall, S_crwall],
    [S_tlcorn, S_trcorn, S_brcorn, S_tdwall, S_tlwall, S_crwall],
    [S_trcorn, S_brcorn, S_blcorn, S_tlwall, S_tuwall, S_crwall],
];
const C_BL: usize = 0;
const C_TL: usize = 1;
const C_TR: usize = 2;
const C_BR: usize = 3;
const C_TRCORN: usize = 0;
const C_BRCORN: usize = 1;
const C_BLCORN: usize = 2;
const C_TLWALL: usize = 3;
const C_TUWALL: usize = 4;
const C_CRWALL: usize = 5;

/// Reports a T wall whose seen angles make no sense. C reports it with
/// `impossible()` and goes on; no consistent level can get here.
/// C: display.c:t_warn()
fn warn_of_bad_wall(level: &crate::dungeon::level::Cell) {
    let wall_name = match level.terrain {
        Terrain::TUpWall => "tuwall",
        Terrain::TLeftWall => "tlwall",
        Terrain::TRightWall => "trwall",
        Terrain::TDownWall => "tdwall",
        Terrain::VerticalWall => "vwall",
        Terrain::HorizontalWall => "hwall",
        Terrain::TopLeftCorner => "tlcorner",
        Terrain::TopRightCorner => "trcorner",
        Terrain::BottomLeftCorner => "blcorner",
        Terrain::BottomRightCorner => "brcorner",
        _ => "unknown",
    };
    unreachable!(
        "wall_angle: {wall_name}: case {}: (impossible): back_to_glyph() calls wall_angle() only \
         for seen walls, and the cases before this match every nonzero set of seen angles",
        level.door_flags & WM_MASK
    );
}

/// Which wall symbol a wall shows, from the angles it was seen from and
/// its wall mode.
/// C: display.c:wall_angle()
pub(super) fn wall_angle(
    cell: &crate::dungeon::level::Cell,
    seen_angles: u8,
) -> Result<u32, String> {
    let only = |angles: u8, bits: u8| angles & bits != 0 && angles & !bits == 0;
    let mode = cell.door_flags & WM_MASK;
    let mut seen_angles = seen_angles;
    Ok(match cell.terrain {
        Terrain::TUpWall | Terrain::TLeftWall | Terrain::TRightWall | Terrain::TDownWall => {
            let row = match cell.terrain {
                Terrain::TUpWall => {
                    seen_angles = seen_angles.rotate_right(4);
                    WALL_MATRIX[T_U]
                }
                Terrain::TLeftWall => {
                    seen_angles = seen_angles.rotate_right(2);
                    WALL_MATRIX[T_L]
                }
                Terrain::TRightWall => {
                    seen_angles = seen_angles.rotate_right(6);
                    WALL_MATRIX[T_R]
                }
                _ => WALL_MATRIX[T_D],
            };
            let column = match mode {
                0 => {
                    if seen_angles == SV4 {
                        T_TLCORN
                    } else if seen_angles == SV6 {
                        T_TRCORN
                    } else if seen_angles & (SV3 | SV5 | SV7) != 0
                        || (seen_angles & SV4 != 0 && seen_angles & SV6 != 0)
                    {
                        T_TDWALL
                    } else if seen_angles & (SV0 | SV1 | SV2) != 0 {
                        if seen_angles & (SV4 | SV6) != 0 {
                            T_TDWALL
                        } else {
                            T_HWALL
                        }
                    } else {
                        warn_of_bad_wall(cell);
                        T_STONE
                    }
                }
                WM_T_LONG => {
                    if seen_angles & (SV3 | SV4) != 0 && seen_angles & (SV5 | SV6 | SV7) == 0 {
                        T_TLCORN
                    } else if seen_angles & (SV6 | SV7) != 0 && seen_angles & (SV3 | SV4 | SV5) == 0
                    {
                        T_TRCORN
                    } else if seen_angles & SV5 != 0
                        || (seen_angles & (SV3 | SV4) != 0 && seen_angles & (SV6 | SV7) != 0)
                    {
                        T_TDWALL
                    } else {
                        if !only(seen_angles, SV0 | SV1 | SV2) {
                            warn_of_bad_wall(cell);
                        }
                        T_STONE
                    }
                }
                WM_T_BL => {
                    if only(seen_angles, SV4 | SV5) {
                        T_TLCORN
                    } else if seen_angles & (SV0 | SV1 | SV2 | SV7) != 0
                        && seen_angles & (SV3 | SV4 | SV5) == 0
                    {
                        T_HWALL
                    } else if only(seen_angles, SV6) {
                        T_STONE
                    } else {
                        T_TDWALL
                    }
                }
                WM_T_BR => {
                    if only(seen_angles, SV5 | SV6) {
                        T_TRCORN
                    } else if seen_angles & (SV0 | SV1 | SV2 | SV3) != 0
                        && seen_angles & (SV5 | SV6 | SV7) == 0
                    {
                        T_HWALL
                    } else if only(seen_angles, SV4) {
                        T_STONE
                    } else {
                        T_TDWALL
                    }
                }
                _ => return Err(format!("wall_angle: unknown T wall mode {mode}")),
            };
            row[column]
        }
        Terrain::SecretDoor if cell.can_dig => S_tree,
        Terrain::SecretDoor if cell.horizontal => horizontal_wall_angle(mode, seen_angles)?,
        Terrain::SecretDoor | Terrain::VerticalWall => match mode {
            0 => {
                if seen_angles != 0 {
                    S_vwall
                } else {
                    S_stone
                }
            }
            1 if seen_angles & (SV1 | SV2 | SV3 | SV4 | SV5) != 0 => S_vwall,
            2 if seen_angles & (SV0 | SV1 | SV5 | SV6 | SV7) != 0 => S_vwall,
            1 | 2 => S_stone,
            _ => return Err(format!("wall_angle: unknown vwall mode {mode}")),
        },
        Terrain::HorizontalWall => horizontal_wall_angle(mode, seen_angles)?,
        Terrain::TopLeftCorner => corner(mode, seen_angles, S_tlcorn, SV3 | SV4 | SV5, SV4)?,
        Terrain::TopRightCorner => corner(mode, seen_angles, S_trcorn, SV5 | SV6 | SV7, SV6)?,
        Terrain::BottomLeftCorner => corner(mode, seen_angles, S_blcorn, SV1 | SV2 | SV3, SV2)?,
        Terrain::BottomRightCorner => corner(mode, seen_angles, S_brcorn, SV7 | SV0 | SV1, SV0)?,
        Terrain::CrossWall => match mode {
            0 => {
                if seen_angles == SV0 {
                    S_brcorn
                } else if seen_angles == SV2 {
                    S_blcorn
                } else if seen_angles == SV4 {
                    S_tlcorn
                } else if seen_angles == SV6 {
                    S_trcorn
                } else if seen_angles & !(SV0 | SV1 | SV2) == 0
                    && (seen_angles & SV1 != 0 || seen_angles == (SV0 | SV2))
                {
                    S_tuwall
                } else if seen_angles & !(SV2 | SV3 | SV4) == 0
                    && (seen_angles & SV3 != 0 || seen_angles == (SV2 | SV4))
                {
                    S_trwall
                } else if seen_angles & !(SV4 | SV5 | SV6) == 0
                    && (seen_angles & SV5 != 0 || seen_angles == (SV4 | SV6))
                {
                    S_tdwall
                } else if seen_angles & !(SV0 | SV6 | SV7) == 0
                    && (seen_angles & SV7 != 0 || seen_angles == (SV0 | SV6))
                {
                    S_tlwall
                } else {
                    S_crwall
                }
            }
            WM_X_TL | WM_X_TR | WM_X_BL | WM_X_BR => {
                let row = match mode {
                    WM_X_TL => {
                        seen_angles = seen_angles.rotate_right(4);
                        CROSS_MATRIX[C_TL]
                    }
                    WM_X_TR => {
                        seen_angles = seen_angles.rotate_right(6);
                        CROSS_MATRIX[C_TR]
                    }
                    WM_X_BL => {
                        seen_angles = seen_angles.rotate_right(2);
                        CROSS_MATRIX[C_BL]
                    }
                    _ => CROSS_MATRIX[C_BR],
                };
                if seen_angles == SV4 {
                    S_stone
                } else {
                    seen_angles &= !SV4;
                    let column = if seen_angles == SV0 {
                        C_BRCORN
                    } else if seen_angles & (SV2 | SV3) != 0 {
                        if seen_angles & (SV5 | SV6 | SV7) != 0 {
                            C_CRWALL
                        } else if seen_angles & (SV0 | SV1) != 0 {
                            C_TUWALL
                        } else {
                            C_BLCORN
                        }
                    } else if seen_angles & (SV5 | SV6) != 0 {
                        if seen_angles & (SV1 | SV2 | SV3) != 0 {
                            C_CRWALL
                        } else if seen_angles & (SV0 | SV7) != 0 {
                            C_TLWALL
                        } else {
                            C_TRCORN
                        }
                    } else if seen_angles & SV1 != 0 {
                        if seen_angles & SV7 != 0 {
                            C_CRWALL
                        } else {
                            C_TUWALL
                        }
                    } else if seen_angles & SV7 != 0 {
                        if seen_angles & SV1 != 0 {
                            C_CRWALL
                        } else {
                            C_TLWALL
                        }
                    } else {
                        unreachable!(
                            "wall_angle: bottom of crwall check: the cases above match every angle left once SV4 is taken out"
                        );
                    };
                    row[column]
                }
            }
            WM_X_TLBR => {
                if only(seen_angles, SV1 | SV2 | SV3) {
                    S_blcorn
                } else if only(seen_angles, SV5 | SV6 | SV7) {
                    S_trcorn
                } else if only(seen_angles, SV0 | SV4) {
                    S_stone
                } else {
                    S_crwall
                }
            }
            WM_X_BLTR => {
                if only(seen_angles, SV0 | SV1 | SV7) {
                    S_brcorn
                } else if only(seen_angles, SV3 | SV4 | SV5) {
                    S_tlcorn
                } else if only(seen_angles, SV2 | SV6) {
                    S_stone
                } else {
                    S_crwall
                }
            }
            _ => return Err("wall_angle: unknown crosswall mode".to_owned()),
        },
        other => unreachable!(
            "wall_angle: unexpected wall type {other:?}: back_to_glyph() calls this only for walls and secret doors"
        ),
    })
}

/// The horizontal-wall case of `wall_angle()`.
fn horizontal_wall_angle(mode: u8, seen_angles: u8) -> Result<u32, String> {
    Ok(match mode {
        0 => {
            if seen_angles != 0 {
                S_hwall
            } else {
                S_stone
            }
        }
        1 if seen_angles & (SV3 | SV4 | SV5 | SV6 | SV7) != 0 => S_hwall,
        2 if seen_angles & (SV0 | SV1 | SV2 | SV3 | SV7) != 0 => S_hwall,
        1 | 2 => S_stone,
        _ => return Err(format!("wall_angle: unknown hwall mode {mode}")),
    })
}

/// C macro: display.c:set_corner()
fn corner(mode: u8, seen_angles: u8, which: u32, outer: u8, inner: u8) -> Result<u32, String> {
    Ok(match mode {
        0 => which,
        WM_C_OUTER => {
            if seen_angles & outer != 0 {
                which
            } else {
                S_stone
            }
        }
        WM_C_INNER => {
            if seen_angles & !inner != 0 {
                which
            } else {
                S_stone
            }
        }
        _ => return Err(format!("wall_angle: unknown corner mode {mode}")),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dungeon::level::Cell;

    fn angle(terrain: Terrain, mode: u8, seen_angles: u8) -> Result<u32, String> {
        let cell = Cell {
            terrain,
            door_flags: mode,
            ..Cell::default()
        };
        wall_angle(&cell, seen_angles)
    }

    fn check(cases: &[(Terrain, u8, u8, u32)]) {
        for &(terrain, mode, seen_angles, symbol) in cases {
            assert_eq!(
                angle(terrain, mode, seen_angles),
                Ok(symbol),
                "{terrain:?} mode {mode} seen {seen_angles:#04x}"
            );
        }
    }

    /// C's wall_angle() in display.c, for T walls: the other three kinds
    /// are rotated onto the downward T, and each wall mode picks a corner,
    /// a straight wall, stone or the whole T from the angles seen.
    #[test]
    fn t_walls_show_the_part_seen() {
        use Terrain::{TDownWall, TLeftWall, TRightWall, TUpWall};
        check(&[
            (TDownWall, 0, SV4, S_tlcorn),
            (TDownWall, 0, SV6, S_trcorn),
            (TDownWall, 0, SV5, S_tdwall),
            (TDownWall, 0, SV4 | SV6, S_tdwall),
            (TDownWall, 0, SV1, S_hwall),
            (TDownWall, 0, SV0 | SV4, S_tdwall),
            (TUpWall, 0, SV0, S_brcorn),
            (TLeftWall, 0, SV0, S_brcorn),
            (TRightWall, 0, SV2, S_blcorn),
            (TDownWall, WM_T_LONG, SV3, S_tlcorn),
            (TDownWall, WM_T_LONG, SV7, S_trcorn),
            (TDownWall, WM_T_LONG, SV5, S_tdwall),
            (TDownWall, WM_T_LONG, SV3 | SV7, S_tdwall),
            (TDownWall, WM_T_LONG, SV1, S_stone),
            (TDownWall, WM_T_BL, SV4 | SV5, S_tlcorn),
            (TDownWall, WM_T_BL, SV0 | SV7, S_hwall),
            (TDownWall, WM_T_BL, SV6, S_stone),
            (TDownWall, WM_T_BL, SV3 | SV6, S_tdwall),
            (TDownWall, WM_T_BR, SV5 | SV6, S_trcorn),
            (TDownWall, WM_T_BR, SV0 | SV3, S_hwall),
            (TDownWall, WM_T_BR, SV4, S_stone),
            (TDownWall, WM_T_BR, SV1 | SV7, S_tdwall),
        ]);
        assert_eq!(
            angle(TDownWall, 4, SV0),
            Err("wall_angle: unknown T wall mode 4".to_owned())
        );
    }

    /// C's wall_angle() in display.c, for straight walls and secret doors:
    /// a wall mode hides the wall when it is seen only from one side; a
    /// secret door in a tree is a tree, and a horizontal one is drawn as a
    /// horizontal wall.
    #[test]
    fn straight_walls_and_secret_doors_show_from_their_side() {
        use Terrain::{HorizontalWall, SecretDoor, VerticalWall};
        check(&[
            (VerticalWall, 0, 0, S_stone),
            (VerticalWall, 0, SV7, S_vwall),
            (VerticalWall, 1, SV1, S_vwall),
            (VerticalWall, 1, SV0 | SV6 | SV7, S_stone),
            (VerticalWall, 2, SV0, S_vwall),
            (VerticalWall, 2, SV2 | SV3 | SV4, S_stone),
            (HorizontalWall, 0, SV2, S_hwall),
            (HorizontalWall, 1, SV3, S_hwall),
            (HorizontalWall, 1, SV0 | SV1 | SV2, S_stone),
            (HorizontalWall, 2, SV0, S_hwall),
            (HorizontalWall, 2, SV4 | SV5 | SV6, S_stone),
            (SecretDoor, 0, SV0, S_vwall),
            (SecretDoor, 1, SV0, S_stone),
        ]);
        let tree = Cell {
            terrain: SecretDoor,
            can_dig: true,
            horizontal: true,
            ..Cell::default()
        };
        assert_eq!(wall_angle(&tree, 0), Ok(S_tree));
        let horizontal = Cell {
            terrain: SecretDoor,
            horizontal: true,
            door_flags: 1,
            ..Cell::default()
        };
        assert_eq!(wall_angle(&horizontal, SV3), Ok(S_hwall));
        assert_eq!(wall_angle(&horizontal, SV1), Ok(S_stone));
        assert_eq!(
            angle(VerticalWall, 3, SV0),
            Err("wall_angle: unknown vwall mode 3".to_owned())
        );
        assert_eq!(
            angle(HorizontalWall, 5, SV0),
            Err("wall_angle: unknown hwall mode 5".to_owned())
        );
    }

    /// C's set_corner() in wall_angle() in display.c: a plain corner always
    /// shows; an outer corner needs one of its three outer angles, an inner
    /// corner any angle but its inner one.
    #[test]
    fn corners_show_unless_seen_only_from_the_hidden_side() {
        use Terrain::{BottomLeftCorner, BottomRightCorner, TopLeftCorner, TopRightCorner};
        check(&[
            (TopLeftCorner, 0, 0, S_tlcorn),
            (TopLeftCorner, WM_C_OUTER, SV4, S_tlcorn),
            (TopLeftCorner, WM_C_OUTER, SV0 | SV1, S_stone),
            (TopLeftCorner, WM_C_INNER, SV4, S_stone),
            (TopLeftCorner, WM_C_INNER, SV4 | SV0, S_tlcorn),
            (TopRightCorner, WM_C_OUTER, SV7, S_trcorn),
            (TopRightCorner, WM_C_INNER, SV6, S_stone),
            (BottomLeftCorner, WM_C_OUTER, SV1, S_blcorn),
            (BottomLeftCorner, WM_C_OUTER, SV4, S_stone),
            (BottomLeftCorner, WM_C_INNER, SV2, S_stone),
            (BottomRightCorner, WM_C_OUTER, SV0, S_brcorn),
            (BottomRightCorner, WM_C_OUTER, SV4, S_stone),
            (BottomRightCorner, WM_C_INNER, SV1, S_brcorn),
        ]);
    }

    /// C's wall_angle() in display.c, for cross walls: with no mode the
    /// angles seen pick a corner, a T or the cross; the four corner modes
    /// are rotated onto the bottom right one; the two diagonal modes hide
    /// the cross seen only along their diagonal.
    #[test]
    fn cross_walls_show_the_part_seen() {
        use Terrain::CrossWall;
        check(&[
            (CrossWall, 0, SV0, S_brcorn),
            (CrossWall, 0, SV2, S_blcorn),
            (CrossWall, 0, SV4, S_tlcorn),
            (CrossWall, 0, SV6, S_trcorn),
            (CrossWall, 0, SV1, S_tuwall),
            (CrossWall, 0, SV0 | SV2, S_tuwall),
            (CrossWall, 0, SV3, S_trwall),
            (CrossWall, 0, SV2 | SV4, S_trwall),
            (CrossWall, 0, SV5, S_tdwall),
            (CrossWall, 0, SV4 | SV6, S_tdwall),
            (CrossWall, 0, SV7, S_tlwall),
            (CrossWall, 0, SV0 | SV6, S_tlwall),
            (CrossWall, 0, SV0 | SV4, S_crwall),
            (CrossWall, WM_X_BR, SV4, S_stone),
            (CrossWall, WM_X_BR, SV0, S_brcorn),
            (CrossWall, WM_X_BR, SV0 | SV4, S_brcorn),
            (CrossWall, WM_X_BR, SV2, S_blcorn),
            (CrossWall, WM_X_BR, SV1 | SV2, S_tuwall),
            (CrossWall, WM_X_BR, SV3 | SV6, S_crwall),
            (CrossWall, WM_X_BR, SV5, S_trcorn),
            (CrossWall, WM_X_BR, SV6 | SV7, S_tlwall),
            (CrossWall, WM_X_BR, SV1, S_tuwall),
            (CrossWall, WM_X_BR, SV1 | SV7, S_crwall),
            (CrossWall, WM_X_BR, SV7, S_tlwall),
            (CrossWall, WM_X_TL, SV0, S_stone),
            (CrossWall, WM_X_TL, SV4, S_tlcorn),
            (CrossWall, WM_X_BL, SV2, S_blcorn),
            (CrossWall, WM_X_BL, SV6, S_stone),
            (CrossWall, WM_X_TR, SV6, S_trcorn),
            (CrossWall, WM_X_TLBR, SV1 | SV2, S_blcorn),
            (CrossWall, WM_X_TLBR, SV5, S_trcorn),
            (CrossWall, WM_X_TLBR, SV0 | SV4, S_stone),
            (CrossWall, WM_X_TLBR, SV1 | SV5, S_crwall),
            (CrossWall, WM_X_BLTR, SV0 | SV7, S_brcorn),
            (CrossWall, WM_X_BLTR, SV4, S_tlcorn),
            (CrossWall, WM_X_BLTR, SV2, S_stone),
            (CrossWall, WM_X_BLTR, SV2 | SV3, S_crwall),
        ]);
        assert_eq!(
            angle(CrossWall, 7, SV0),
            Err("wall_angle: unknown crosswall mode".to_owned())
        );
    }
}
