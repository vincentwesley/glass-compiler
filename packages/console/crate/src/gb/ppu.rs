//! The picture processing unit: 160×144 pixels drawn one line at a time from
//! 8×8 tiles (background, window) and up to 40 sprites, with the mode timing
//! and interrupts games depend on. Each pixel remembers where it came from,
//! for the page's pixel explainer.
//!
//! In Game Boy Color mode (`cgb`) there are two VRAM banks, eight background
//! and eight sprite palettes of four 15-bit colours each, and a second tile
//! map in bank 1 giving every background tile its palette, bank, flips and
//! priority. Sprites then take their priority from their place in OAM.

pub const LCD_W: usize = 160;
pub const LCD_H: usize = 144;

/// Where a pixel on the screen came from.
#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub struct Origin {
    /// 0 background, 1 window, 2 sprite, 3 nothing (LCD or layers off).
    pub layer: u8,
    /// Tile number (sprites: the OAM entry's tile).
    pub tile: u8,
    /// Address of the tile's data, and the row and column within it.
    pub tile_addr: u16,
    pub row: u8,
    pub col: u8,
    /// Sprites: index in OAM (0–39).
    pub sprite: u8,
    /// The 2-bit colour index before the palette.
    pub color: u8,
    /// Game Boy Color: the palette (0–7) and the VRAM bank of the tile.
    pub palette: u8,
    pub bank: u8,
}

/// A 15-bit colour (bits 0–4 red, 5–9 green, 10–14 blue) for each DMG shade, lightest first.
pub const DMG_RGB: [u16; 4] = [0x7FFF, 0x56B5, 0x294A, 0x0000];

#[derive(Clone)]
pub struct Ppu {
    pub vram: Vec<u8>,
    pub oam: Vec<u8>,
    pub lcdc: u8,
    stat: u8,
    pub scy: u8,
    pub scx: u8,
    pub ly: u8,
    pub lyc: u8,
    pub bgp: u8,
    pub obp0: u8,
    pub obp1: u8,
    pub wy: u8,
    pub wx: u8,
    pub mode: u8,
    dot: u32,
    window_line: u8,
    window_drawn: bool,
    stat_line: bool,
    /// Shades 0 (lightest) to 3 for each pixel of the last finished frame being drawn
    /// (Game Boy Color: the colour's index in its palette).
    pub frame: Vec<u8>,
    /// Each pixel's colour, 15-bit (`DMG_RGB` for the shades on a DMG).
    pub rgb: Vec<u16>,
    /// Game Boy Color mode.
    pub cgb: bool,
    /// The VRAM bank the CPU sees (0 or 1).
    pub vbk: u8,
    /// Palette memory: 8 palettes × 4 colours × 2 bytes, for the background and for sprites.
    pub bg_pal: [u8; 64],
    pub ob_pal: [u8; 64],
    bcps: u8,
    ocps: u8,
    /// Sprite priority: 0 by OAM order (Game Boy Color), 1 by X as on the DMG.
    opri: u8,
    /// Set when a visible line's H-blank begins (HDMA copies a block then).
    pub hblank: bool,
    pub origin: Vec<Origin>,
    pub frames: u64,
    pub irq_vblank: bool,
    pub irq_stat: bool,
}

impl Default for Ppu {
    fn default() -> Self {
        Ppu {
            vram: vec![0; 0x4000],
            oam: vec![0; 0xA0],
            lcdc: 0x91,
            stat: 0x85,
            scy: 0,
            scx: 0,
            ly: 0,
            lyc: 0,
            bgp: 0xFC,
            obp0: 0xFF,
            obp1: 0xFF,
            wy: 0,
            wx: 0,
            mode: 1,
            dot: 400,
            window_line: 0,
            window_drawn: false,
            stat_line: false,
            frame: vec![0; LCD_W * LCD_H],
            rgb: vec![0x7FFF; LCD_W * LCD_H],
            cgb: false,
            vbk: 0,
            // The boot ROM leaves the background palettes white.
            bg_pal: [0xFF; 64],
            ob_pal: [0; 64],
            bcps: 0,
            ocps: 0,
            opri: 1,
            hblank: false,
            origin: vec![
                Origin {
                    layer: 3,
                    ..Default::default()
                };
                LCD_W * LCD_H
            ],
            frames: 0,
            irq_vblank: false,
            irq_stat: false,
        }
    }
}

impl Ppu {
    pub fn lcd_on(&self) -> bool {
        self.lcdc & 0x80 != 0
    }

    /// Switches to Game Boy Color mode (at power on).
    pub fn set_cgb(&mut self) {
        self.cgb = true;
        self.opri = 0;
    }

    fn vram_index(&self, addr: u16) -> usize {
        self.vbk as usize * 0x2000 + (addr - 0x8000) as usize
    }

    /// A palette colour: `pal` is `bg_pal` or `ob_pal`, `p` the palette, `c` the colour index.
    pub fn color(pal: &[u8; 64], p: u8, c: u8) -> u16 {
        let i = p as usize * 8 + c as usize * 2;
        (pal[i] as u16 | (pal[i + 1] as u16) << 8) & 0x7FFF
    }

    pub fn read(&self, addr: u16) -> u8 {
        let locked = self.lcd_on() && self.mode == 3;
        match addr {
            0x8000..=0x9FFF => {
                if locked {
                    0xFF
                } else {
                    self.vram[self.vram_index(addr)]
                }
            }
            0xFF4F if self.cgb => 0xFE | self.vbk,
            0xFF68 if self.cgb => 0x40 | self.bcps,
            0xFF69 if self.cgb && !locked => self.bg_pal[(self.bcps & 0x3F) as usize],
            0xFF6A if self.cgb => 0x40 | self.ocps,
            0xFF6B if self.cgb && !locked => self.ob_pal[(self.ocps & 0x3F) as usize],
            0xFF6C if self.cgb => 0xFE | self.opri,
            0xFE00..=0xFE9F => {
                if self.lcd_on() && (self.mode == 2 || self.mode == 3) {
                    0xFF
                } else {
                    self.oam[(addr - 0xFE00) as usize]
                }
            }
            0xFF40 => self.lcdc,
            0xFF41 => {
                0x80 | (self.stat & 0x78)
                    | (((self.ly == self.lyc) as u8) << 2)
                    | if self.lcd_on() { self.mode } else { 0 }
            }
            0xFF42 => self.scy,
            0xFF43 => self.scx,
            0xFF44 => self.ly,
            0xFF45 => self.lyc,
            0xFF47 => self.bgp,
            0xFF48 => self.obp0,
            0xFF49 => self.obp1,
            0xFF4A => self.wy,
            0xFF4B => self.wx,
            _ => 0xFF,
        }
    }

    pub fn write(&mut self, addr: u16, v: u8) {
        let locked = self.lcd_on() && self.mode == 3;
        match addr {
            0x8000..=0x9FFF => {
                if !locked {
                    let i = self.vram_index(addr);
                    self.vram[i] = v;
                }
            }
            0xFF4F if self.cgb => self.vbk = v & 1,
            0xFF68 if self.cgb => self.bcps = v & 0xBF,
            0xFF69 if self.cgb => {
                if !locked {
                    self.bg_pal[(self.bcps & 0x3F) as usize] = v;
                }
                // The index still advances when the write is blocked.
                if self.bcps & 0x80 != 0 {
                    self.bcps = 0x80 | ((self.bcps + 1) & 0x3F);
                }
            }
            0xFF6A if self.cgb => self.ocps = v & 0xBF,
            0xFF6B if self.cgb => {
                if !locked {
                    self.ob_pal[(self.ocps & 0x3F) as usize] = v;
                }
                if self.ocps & 0x80 != 0 {
                    self.ocps = 0x80 | ((self.ocps + 1) & 0x3F);
                }
            }
            0xFF6C if self.cgb => self.opri = v & 1,
            0xFE00..=0xFE9F => {
                if !(self.lcd_on() && (self.mode == 2 || self.mode == 3)) {
                    self.oam[(addr - 0xFE00) as usize] = v;
                }
            }
            0xFF40 => {
                let was_on = self.lcd_on();
                self.lcdc = v;
                if was_on && !self.lcd_on() {
                    // Off: LY resets and the screen goes blank.
                    self.ly = 0;
                    self.dot = 0;
                    self.mode = 0;
                    self.frame.fill(0);
                    self.rgb.fill(0x7FFF);
                } else if !was_on && self.lcd_on() {
                    self.ly = 0;
                    self.dot = 4;
                    self.mode = 2;
                    self.window_line = 0;
                }
                self.update_stat();
            }
            0xFF41 => {
                self.stat = v & 0x78;
                self.update_stat();
            }
            0xFF42 => self.scy = v,
            0xFF43 => self.scx = v,
            0xFF45 => {
                self.lyc = v;
                self.update_stat();
            }
            0xFF47 => self.bgp = v,
            0xFF48 => self.obp0 = v,
            0xFF49 => self.obp1 = v,
            0xFF4A => self.wy = v,
            0xFF4B => self.wx = v,
            _ => {}
        }
    }

    /// The STAT interrupt line: an interrupt fires when it rises.
    fn update_stat(&mut self) {
        let on = self.lcd_on()
            && ((self.stat & 0x40 != 0 && self.ly == self.lyc)
                || (self.stat & 0x08 != 0 && self.mode == 0)
                || (self.stat & 0x10 != 0 && self.mode == 1)
                || (self.stat & 0x20 != 0 && self.mode == 2));
        if on && !self.stat_line {
            self.irq_stat = true;
        }
        self.stat_line = on;
    }

    /// Advances `dots` dots: 4 for one M-cycle, 2 in the Game Boy Color's double speed.
    pub fn step(&mut self, dots: u32) {
        if !self.lcd_on() {
            return;
        }
        for _ in 0..dots {
            self.dot += 1;
            if self.ly < 144 {
                if self.dot == 80 {
                    self.mode = 3;
                } else if self.dot == 80 + 172 {
                    self.render_line();
                    self.mode = 0;
                    self.hblank = true;
                }
            }
            if self.dot == 456 {
                self.dot = 0;
                self.ly += 1;
                if self.ly == 144 {
                    self.mode = 1;
                    self.irq_vblank = true;
                    self.frames += 1;
                } else if self.ly == 154 {
                    self.ly = 0;
                    self.window_line = 0;
                }
                if self.ly < 144 {
                    self.mode = 2;
                }
            }
            self.update_stat();
        }
    }

    fn tile_row(&self, tile_addr: u16, bank: u8, row: u8) -> (u8, u8) {
        let a = bank as usize * 0x2000 + (tile_addr - 0x8000) as usize + row as usize * 2;
        (self.vram[a], self.vram[a + 1])
    }

    fn bg_tile_addr(&self, tile: u8) -> u16 {
        if self.lcdc & 0x10 != 0 {
            0x8000 + tile as u16 * 16
        } else {
            (0x9000i32 + (tile as i8 as i32) * 16) as u16
        }
    }

    #[allow(clippy::needless_range_loop)] // x indexes the line, the frame and the colours together
    fn render_line(&mut self) {
        let ly = self.ly as usize;
        let shade = |pal: u8, c: u8| (pal >> (c * 2)) & 3;
        let cgb = self.cgb;
        let mut bg_color = [0u8; LCD_W];
        // Game Boy Color: the background tile asked to be drawn over sprites.
        let mut bg_prio = [false; LCD_W];
        let window = self.lcdc & 0x20 != 0
            && (cgb || self.lcdc & 0x01 != 0)
            && self.wy as usize <= ly
            && self.wx <= 166;
        self.window_drawn = false;
        for x in 0..LCD_W {
            let i = ly * LCD_W + x;
            if !cgb && self.lcdc & 0x01 == 0 {
                self.frame[i] = shade(self.bgp, 0);
                self.rgb[i] = DMG_RGB[self.frame[i] as usize];
                self.origin[i] = Origin {
                    layer: 3,
                    ..Default::default()
                };
                continue;
            }
            let in_window = window && x + 7 >= self.wx as usize;
            let (map, px, py, layer) = if in_window {
                self.window_drawn = true;
                (
                    if self.lcdc & 0x40 != 0 {
                        0x9C00
                    } else {
                        0x9800
                    },
                    (x + 7 - self.wx as usize) as u8,
                    self.window_line,
                    1,
                )
            } else {
                (
                    if self.lcdc & 0x08 != 0 {
                        0x9C00
                    } else {
                        0x9800
                    },
                    (x as u8).wrapping_add(self.scx),
                    (ly as u8).wrapping_add(self.scy),
                    0,
                )
            };
            let at = map as usize - 0x8000 + (py as usize / 8) * 32 + px as usize / 8;
            let tile = self.vram[at];
            // Bank 1's map: palette (bits 0–2), tile bank (3), X and Y flip (5, 6), priority (7).
            let attr = if cgb { self.vram[0x2000 + at] } else { 0 };
            let addr = self.bg_tile_addr(tile);
            let bank = (attr >> 3) & 1;
            let row = if attr & 0x40 != 0 { 7 - py % 8 } else { py % 8 };
            let col = if attr & 0x20 != 0 { 7 - px % 8 } else { px % 8 };
            let (lo, hi) = self.tile_row(addr, bank, row);
            let bit = 7 - col;
            let c = ((lo >> bit) & 1) | (((hi >> bit) & 1) << 1);
            bg_color[x] = c;
            bg_prio[x] = attr & 0x80 != 0;
            if cgb {
                self.frame[i] = c;
                self.rgb[i] = Self::color(&self.bg_pal, attr & 7, c);
            } else {
                self.frame[i] = shade(self.bgp, c);
                self.rgb[i] = DMG_RGB[self.frame[i] as usize];
            }
            self.origin[i] = Origin {
                layer,
                tile,
                tile_addr: addr,
                row,
                col,
                sprite: 0,
                color: c,
                palette: attr & 7,
                bank,
            };
        }
        if self.window_drawn {
            self.window_line += 1;
        }
        if self.lcdc & 0x02 == 0 {
            return;
        }
        // Sprites: the first ten in OAM order on this line; on DMG the smaller X wins, then OAM
        // order; on the Game Boy Color, OAM order alone.
        let h = if self.lcdc & 0x04 != 0 { 16 } else { 8 };
        let mut line: Vec<usize> = (0..40)
            .filter(|&s| {
                let y = self.oam[s * 4] as i32 - 16;
                (ly as i32) >= y && (ly as i32) < y + h
            })
            .take(10)
            .collect();
        if self.opri & 1 != 0 {
            line.sort_by_key(|&s| (self.oam[s * 4 + 1], s));
        }
        for x in 0..LCD_W {
            for &s in &line {
                let sx = self.oam[s * 4 + 1] as i32 - 8;
                if (x as i32) < sx || (x as i32) >= sx + 8 {
                    continue;
                }
                let attr = self.oam[s * 4 + 3];
                let mut row = (ly as i32 - (self.oam[s * 4] as i32 - 16)) as u8;
                if attr & 0x40 != 0 {
                    row = h as u8 - 1 - row;
                }
                let mut tile = self.oam[s * 4 + 2];
                if h == 16 {
                    tile &= 0xFE;
                }
                let addr = 0x8000 + tile as u16 * 16;
                let bank = if cgb { (attr >> 3) & 1 } else { 0 };
                let (lo, hi) = self.tile_row(addr, bank, row);
                let mut col = (x as i32 - sx) as u8;
                if attr & 0x20 != 0 {
                    col = 7 - col;
                }
                let bit = 7 - col;
                let c = ((lo >> bit) & 1) | (((hi >> bit) & 1) << 1);
                if c == 0 {
                    continue; // transparent: the next sprite may show
                }
                // Game Boy Color: with LCDC bit 0 clear, sprites are always on top.
                let on_top = if cgb {
                    self.lcdc & 0x01 == 0 || bg_color[x] == 0 || (attr & 0x80 == 0 && !bg_prio[x])
                } else {
                    attr & 0x80 == 0 || bg_color[x] == 0
                };
                if on_top {
                    let i = ly * LCD_W + x;
                    if cgb {
                        self.frame[i] = c;
                        self.rgb[i] = Self::color(&self.ob_pal, attr & 7, c);
                    } else {
                        self.frame[i] = shade(
                            if attr & 0x10 != 0 {
                                self.obp1
                            } else {
                                self.obp0
                            },
                            c,
                        );
                        self.rgb[i] = DMG_RGB[self.frame[i] as usize];
                    }
                    self.origin[i] = Origin {
                        layer: 2,
                        tile: self.oam[s * 4 + 2],
                        tile_addr: addr + (row as u16 / 8) * 16,
                        row: row % 8,
                        col,
                        sprite: s as u8,
                        color: c,
                        palette: if cgb { attr & 7 } else { (attr >> 4) & 1 },
                        bank,
                    };
                }
                break;
            }
        }
    }
}
