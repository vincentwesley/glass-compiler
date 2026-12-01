//! The picture processing unit: 160×144 pixels drawn one line at a time from
//! 8×8 tiles (background, window) and up to 40 sprites, with the mode timing
//! and interrupts games depend on. Each pixel remembers where it came from,
//! for the page's pixel explainer.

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
}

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
    /// Shades 0 (lightest) to 3 for each pixel of the last finished frame being drawn.
    pub frame: Vec<u8>,
    pub origin: Vec<Origin>,
    pub frames: u64,
    pub irq_vblank: bool,
    pub irq_stat: bool,
}

impl Default for Ppu {
    fn default() -> Self {
        Ppu {
            vram: vec![0; 0x2000],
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

    pub fn read(&self, addr: u16) -> u8 {
        match addr {
            0x8000..=0x9FFF => {
                if self.lcd_on() && self.mode == 3 {
                    0xFF
                } else {
                    self.vram[(addr - 0x8000) as usize]
                }
            }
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
        match addr {
            0x8000..=0x9FFF => {
                if !(self.lcd_on() && self.mode == 3) {
                    self.vram[(addr - 0x8000) as usize] = v;
                }
            }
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

    /// Advances 4 dots (one M-cycle).
    pub fn step(&mut self) {
        if !self.lcd_on() {
            return;
        }
        for _ in 0..4 {
            self.dot += 1;
            if self.ly < 144 {
                if self.dot == 80 {
                    self.mode = 3;
                } else if self.dot == 80 + 172 {
                    self.render_line();
                    self.mode = 0;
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

    fn tile_row(&self, tile_addr: u16, row: u8) -> (u8, u8) {
        let a = (tile_addr - 0x8000) as usize + row as usize * 2;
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
        let mut bg_color = [0u8; LCD_W];
        let window = self.lcdc & 0x20 != 0
            && self.lcdc & 0x01 != 0
            && self.wy as usize <= ly
            && self.wx <= 166;
        self.window_drawn = false;
        for x in 0..LCD_W {
            let i = ly * LCD_W + x;
            if self.lcdc & 0x01 == 0 {
                self.frame[i] = shade(self.bgp, 0);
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
            let tile = self.vram[map as usize - 0x8000 + (py as usize / 8) * 32 + px as usize / 8];
            let addr = self.bg_tile_addr(tile);
            let (lo, hi) = self.tile_row(addr, py % 8);
            let bit = 7 - (px % 8);
            let c = ((lo >> bit) & 1) | (((hi >> bit) & 1) << 1);
            bg_color[x] = c;
            self.frame[i] = shade(self.bgp, c);
            self.origin[i] = Origin {
                layer,
                tile,
                tile_addr: addr,
                row: py % 8,
                col: px % 8,
                sprite: 0,
                color: c,
            };
        }
        if self.window_drawn {
            self.window_line += 1;
        }
        if self.lcdc & 0x02 == 0 {
            return;
        }
        // Sprites: the first ten in OAM order on this line; on DMG the smaller X wins, then OAM order.
        let h = if self.lcdc & 0x04 != 0 { 16 } else { 8 };
        let mut line: Vec<usize> = (0..40)
            .filter(|&s| {
                let y = self.oam[s * 4] as i32 - 16;
                (ly as i32) >= y && (ly as i32) < y + h
            })
            .take(10)
            .collect();
        line.sort_by_key(|&s| (self.oam[s * 4 + 1], s));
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
                let (lo, hi) = self.tile_row(addr, row);
                let mut col = (x as i32 - sx) as u8;
                if attr & 0x20 != 0 {
                    col = 7 - col;
                }
                let bit = 7 - col;
                let c = ((lo >> bit) & 1) | (((hi >> bit) & 1) << 1);
                if c == 0 {
                    continue; // transparent: the next sprite may show
                }
                if attr & 0x80 == 0 || bg_color[x] == 0 {
                    let i = ly * LCD_W + x;
                    self.frame[i] = shade(
                        if attr & 0x10 != 0 {
                            self.obp1
                        } else {
                            self.obp0
                        },
                        c,
                    );
                    self.origin[i] = Origin {
                        layer: 2,
                        tile: self.oam[s * 4 + 2],
                        tile_addr: addr + (row as u16 / 8) * 16,
                        row: row % 8,
                        col,
                        sprite: s as u8,
                        color: c,
                    };
                }
                break;
            }
        }
    }
}
