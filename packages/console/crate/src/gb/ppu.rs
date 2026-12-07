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

/// The dot of a visible line where mode 3 (drawing) ends and H-blank begins, at its
/// shortest: no scrolling within a tile, no sprites.
const MODE3_END: u32 = 80 + 172;

/// A pixel waiting in the background or sprite queue.
#[derive(Clone, Copy, Default)]
struct Px {
    /// The 2-bit colour index (0 for a sprite: transparent).
    c: u8,
    /// Background: the Game Boy Color's map attribute; sprite: its OAM attribute.
    attr: u8,
    /// Sprite: its OAM index, for the Game Boy Color's priority by OAM order.
    sprite: u8,
    origin: Origin,
}

/// The line being drawn (DECISIONS S46). The model follows SameBoy's (MIT):
/// the background queue starts with 8 junk pixels and the place of the next
/// pixel at -16; the junk and the fine scroll are thrown away until it
/// reaches 0. The fetcher works in two-dot steps (tile number, low byte, high
/// byte, each an address dot then a read dot) and refills the queue only once
/// it is empty. A sprite is fetched when the next place reaches its X - 8,
/// once the fetcher has its tile; the window restarts the fetcher.
#[derive(Clone, Default)]
struct Line {
    bg: [Px; 8],
    bg_pos: u8,
    bg_len: u8,
    /// The sprite queue: `spr_len` pixels from slot 0, the next first.
    spr: [Px; 8],
    spr_len: u8,
    /// The next pixel's place, wrapping: 240 (-16) to 159.
    pos: u8,
    /// The next pixel's X on the LCD.
    lx: u8,
    done: bool,
    startup: u8,
    /// The fetcher: 0–5 its six dots, 6 waiting to push.
    state: u8,
    map_addr: usize,
    data_addr: usize,
    tile: u8,
    attr: u8,
    tile_addr: u16,
    row: u8,
    lo: u8,
    hi: u8,
    /// The fetcher draws the window (SameBoy's wx_triggered), and its next tile.
    window: bool,
    window_fetching: bool,
    window_tile_x: u8,
    /// The OAM scan's sprites in fetch order (by X, then OAM order), and the next.
    sprites: [u8; 10],
    n_sprites: u8,
    next_sprite: u8,
    /// A sprite being fetched: its dot (1–6, 0 none) and what has been read.
    obj_phase: u8,
    obj_tile: u8,
    obj_flags: u8,
    obj_lo: u8,
    during_obj: bool,
    /// BGP, OBP0 and OBP1 as they were a dot ago.
    pal_prev: [u8; 3],
    /// The palettes a pixel leaving now sees: on the DMG a palette written
    /// this dot reads as old OR new, on the Game Boy Color still as old.
    pal_now: [u8; 3],
    /// Game Boy Color: the pixel whose colour is looked up next dot.
    pending: Option<(u16, Px)>,
    /// LCDC a dot ago: the DMG's background enable reaches the pixels a dot late.
    lcdc_prev: u8,
    lcdc_now: u8,
    window_started: bool,
    /// The dot the last pixel left.
    done_dot: u32,
    /// The DMG's window glitch: the next pixel taken is an empty one, the queue waits.
    insert_px: bool,
    /// Turning the window off while it is fetched stops the DMG's push glitch for the line.
    no_push_glitch: bool,
    /// LCDC's TILE_SEL when the fetcher took the data address (Game Boy Color's TILE_SEL glitch).
    last_tileset: bool,
    sel_data: u8,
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
    /// The window's line counter: it counts each start of the window (0xFF before the first).
    window_y: u8,
    /// The line being drawn (mode 3).
    line: Line,
    /// WY matched LY on some line of this frame: the window can start only after that.
    wy_hit: bool,
    stat_line: bool,
    /// The LY=LYC comparison, latched: it only updates while the LCD is on, so
    /// turning the LCD off keeps it (and the STAT line) as they were.
    lyc_eq: bool,
    /// The dot this line's mode 3 ends on: found by running the pipeline
    /// ahead near the end of the line (`find_mode3_end`).
    mode3_end: u32,
    /// The first line after the LCD is turned on, which has no mode 2.
    first_line: bool,
    /// The first frame after the LCD is turned on is not shown: the screen stays blank.
    blank_frame: bool,
    /// Shades 0 (lightest) to 3 for each pixel of the last finished frame being drawn
    /// (Game Boy Color: the colour's index in its palette).
    pub frame: Vec<u8>,
    /// Each pixel's colour, 15-bit (`DMG_RGB` for the shades on a DMG).
    pub rgb: Vec<u16>,
    /// Game Boy Color mode.
    pub cgb: bool,
    /// Game Boy Color hardware, in its own mode or running a DMG cartridge.
    pub cgb_hw: bool,
    /// The CPU runs at double speed (an M-cycle is 2 dots).
    pub double_speed: bool,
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
    /// The DMG: WX was written a dot ago (it cannot start the window a pixel early then).
    wx_changed: bool,
    /// A write that reaches the PPU a few dots late: address, value and dots to go.
    late: Option<(u16, u8, u8)>,
    /// Game Boy Color: TILE_SEL was cleared a dot ago (the fetcher reads mixed tile data).
    tile_sel_glitch: bool,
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
            // The boot ROM hands over late in V-blank, on line 153 (Mooneye's
            // boot_hwio reads LY = 0A a set time later).
            ly: 153,
            lyc: 0,
            bgp: 0xFC,
            obp0: 0xFF,
            obp1: 0xFF,
            wy: 0,
            wx: 0,
            mode: 1,
            dot: 400,
            window_y: 0xFF,
            line: Line::default(),
            wy_hit: false,
            stat_line: false,
            lyc_eq: true,
            mode3_end: MODE3_END,
            first_line: false,
            blank_frame: false,
            frame: vec![0; LCD_W * LCD_H],
            rgb: vec![0x7FFF; LCD_W * LCD_H],
            cgb: false,
            cgb_hw: false,
            double_speed: false,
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
            wx_changed: false,
            late: None,
            tile_sel_glitch: false,
        }
    }
}

impl Ppu {
    pub fn lcd_on(&self) -> bool {
        self.lcdc & 0x80 != 0
    }

    /// Whether LY already reads the next line: in a line's last M-cycle (line 153 aside).
    fn ly_early(&self) -> bool {
        self.lcd_on() && self.ly < 153 && self.dot >= 452
    }

    /// The CPU can't reach VRAM (or palette memory) while the PPU draws: from
    /// one M-cycle before STAT reads mode 3, except on the first line after the
    /// LCD is turned on (Mooneye's lcdon_timing).
    fn vram_locked(&self) -> bool {
        self.lcd_on()
            && (self.mode == 3
                || (self.ly < 144 && !self.first_line && (76..self.mode3_end).contains(&self.dot)))
    }

    /// OAM is closed in modes 2 and 3, from the M-cycle in which LY first reads
    /// the new line.
    fn oam_locked(&self) -> bool {
        self.lcd_on() && (self.mode == 2 || self.mode == 3 || (self.ly < 143 && self.dot >= 452))
    }

    /// Switches to Game Boy Color mode (at power on).
    pub fn set_cgb(&mut self) {
        self.cgb = true;
        self.opri = 0;
    }

    /// Game Boy Color hardware running a DMG cartridge: the boot ROM has written
    /// its colourisation palettes, leaving the indices past them.
    pub fn set_dmg_on_cgb(&mut self) {
        self.cgb_hw = true;
        self.bcps = 0x88;
        self.ocps = 0x90;
        // The boot ROM's colours for a cartridge it does not know (not Nintendo's):
        // background white, green, blue, black; both sprite palettes white, pink, red, black.
        for (i, c) in [0x7FFFu16, 0x1BEF, 0x6180, 0x0000].iter().enumerate() {
            self.bg_pal[i * 2..i * 2 + 2].copy_from_slice(&c.to_le_bytes());
        }
        for (i, c) in [0x7FFFu16, 0x421F, 0x1CF2, 0x0000].iter().enumerate() {
            self.ob_pal[i * 2..i * 2 + 2].copy_from_slice(&c.to_le_bytes());
            self.ob_pal[8 + i * 2..8 + i * 2 + 2].copy_from_slice(&c.to_le_bytes());
        }
    }

    /// A DMG-mode pixel's colour: the grey shade on a DMG, or on Game Boy Color hardware
    /// the shade looked up in the colourisation palettes (`which` 0 background, 1 and 2 OBP0/OBP1).
    fn dmg_rgb(&self, which: u8, shade: u8) -> u16 {
        if !self.cgb_hw {
            DMG_RGB[shade as usize]
        } else if which == 0 {
            Self::color(&self.bg_pal, 0, shade)
        } else {
            Self::color(&self.ob_pal, which - 1, shade)
        }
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
        let locked = self.vram_locked();
        match addr {
            0x8000..=0x9FFF => {
                if locked {
                    0xFF
                } else {
                    self.vram[self.vram_index(addr)]
                }
            }
            // On Game Boy Color hardware running a DMG cartridge, VBK and the
            // palette indices still read back (the palettes themselves do not).
            0xFF4F if self.cgb_hw => 0xFE | self.vbk,
            0xFF68 if self.cgb_hw => 0x40 | self.bcps,
            0xFF69 if self.cgb && !locked => self.bg_pal[(self.bcps & 0x3F) as usize],
            0xFF6A if self.cgb_hw => 0x40 | self.ocps,
            0xFF6B if self.cgb && !locked => self.ob_pal[(self.ocps & 0x3F) as usize],
            0xFF6C if self.cgb => 0xFE | self.opri,
            0xFE00..=0xFE9F => {
                if self.oam_locked() {
                    0xFF
                } else {
                    self.oam[(addr - 0xFE00) as usize]
                }
            }
            0xFF40 => self.lcdc,
            0xFF41 => {
                0x80 | (self.stat & 0x78)
                    | ((self.lyc_eq as u8) << 2)
                    | if self.lcd_on() { self.mode } else { 0 }
            }
            0xFF42 => self.scy,
            0xFF43 => self.scx,
            // LY reads the next line from the last M-cycle of a line, when that
            // line's mode 2 interrupt also rises (line 153 aside).
            0xFF44 if self.ly_early() => self.ly + 1,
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
        if let Some((a, v, _)) = self.late.take() {
            self.apply(a, v);
        }
        if addr == 0xFF4B && !self.cgb_hw && self.lcd_on() {
            // The DMG's WX reaches the window check 3 dots after the write
            // lands (Mealybug's wx_*_change; SameBoy's WX_DMG conflict).
            self.late = Some((addr, v, 3));
        } else {
            self.apply(addr, v);
        }
    }

    /// A write reaching the PPU.
    fn apply(&mut self, addr: u16, v: u8) {
        let old_lcdc = self.lcdc;
        // Writes are only refused in mode 3 itself.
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
                // Writes go through in the M-cycle before mode 3 and while LY
                // reads early.
                if !(self.lcd_on() && ((self.mode == 2 && self.dot < 76) || self.mode == 3)) {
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
                    // The first line after turning on has no mode 2: it reads as
                    // mode 0 (and OAM stays open) until mode 3 starts.
                    self.ly = 0;
                    self.dot = 0;
                    self.mode = 0;
                    self.first_line = true;
                    self.blank_frame = true;
                    self.window_y = 0xFF;
                    self.wy_hit = false;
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
            0xFF4B => {
                self.wx = v;
                self.wx_changed = !self.cgb_hw;
            }
            _ => {}
        }
        if addr == 0xFF40 {
            if self.cgb_hw && old_lcdc & !v & 0x10 != 0 {
                self.tile_sel_glitch = true;
            }
            if !self.cgb_hw
                && v & 0x02 == 0
                && self.mode == 3
                && (self.line.pos == 0 || self.line.obj_phase > 0)
            {
                // SameBoy's DMG LCDC hack: turning sprites off at the line's
                // first pixel, or while one is fetched, is seen at once.
                self.line.lcdc_prev &= !0x02;
            }
            if !self.cgb_hw && old_lcdc & !v & 0x20 != 0 && self.line.window_fetching {
                self.line.no_push_glitch = true;
            }
        }
    }

    /// The STAT interrupt line: an interrupt fires when it rises. While the
    /// LCD is off nothing changes: the comparison and the line keep their values.
    ///
    /// The mode 0 and mode 2 conditions rise one M-cycle (4 dots) before STAT
    /// reads the new mode (Mooneye's intr_2_* tests), and the mode 2 condition
    /// also rises as V-blank starts at line 144: with the V-blank interrupt on
    /// a DMG, one M-cycle before it on Game Boy Color hardware.
    fn update_stat(&mut self) {
        if !self.lcd_on() {
            return;
        }
        // In the M-cycle in which LY reads the next line, the comparison is false.
        self.lyc_eq = self.ly == self.lyc && !self.ly_early();
        // One M-cycle: 2 dots in double speed.
        let m = if self.double_speed { 2 } else { 4 };
        let hblank = self.mode == 0 || (self.ly < 144 && self.dot >= self.mode3_end - m);
        let oam = self.mode == 2
            || (self.ly < 143 && self.dot >= 452)
            || if self.cgb_hw {
                self.ly == 143 && self.dot >= 452
            } else {
                self.ly == 144 && self.dot == 0
            };
        // The interrupt sees the new line's comparison a dot after LY changes,
        // within the M-cycle in which the flag still reads false.
        // In the first frame the interrupt sees the next line's comparison a
        // dot after LY changes (`late_lyc`), while the flag still reads false.
        let lyc_irq = self.lyc_eq || (self.lyc_next() && self.dot > 452);
        let on = (self.stat & 0x40 != 0 && lyc_irq)
            || (self.stat & 0x08 != 0 && hblank)
            || (self.stat & 0x10 != 0 && self.mode == 1)
            || (self.stat & 0x20 != 0 && oam);
        if on && !self.stat_line {
            self.irq_stat = true;
        }
        self.stat_line = on;
    }

    /// Whether the LY=LYC interrupt already sees the next visible line: in the
    /// first frame after the LCD is turned on (Gambatte's sprites tests).
    fn lyc_next(&self) -> bool {
        self.blank_frame && self.ly_early() && self.ly < 143 && self.ly + 1 == self.lyc
    }

    /// The M-cycle in which LY reads the next line ends: a dot into it the PPU
    /// compares LYC with the new line, after the CPU's access in it (a write to
    /// LYC then still counts) and before the CPU looks for interrupts
    /// (Gambatte's sprites tests, Wilbert Pol's ly_lyc and ly_lyc_write).
    pub fn late_lyc(&mut self) {
        if self.lcd_on()
            && self.dot == 452
            && self.lyc_next()
            && self.stat & 0x40 != 0
            && !self.stat_line
        {
            self.irq_stat = true;
            self.stat_line = true;
        }
    }

    fn sprite_height(&self) -> i32 {
        if self.lcdc & 0x04 != 0 {
            16
        } else {
            8
        }
    }

    /// The sprites on this line: the first ten in OAM order whose rows cover it.
    fn line_sprites(&self) -> Vec<usize> {
        let (ly, h) = (self.ly as i32, self.sprite_height());
        (0..40)
            .filter(|&s| {
                let y = self.oam[s * 4] as i32 - 16;
                ly >= y && ly < y + h
            })
            .take(10)
            .collect()
    }

    /// Advances `dots` dots: 4 for one M-cycle, 2 in the Game Boy Color's double speed.
    pub fn step(&mut self, dots: u32) {
        if !self.lcd_on() {
            return;
        }
        for _ in 0..dots {
            if let Some((a, v, n)) = self.late {
                if n <= 1 {
                    self.late = None;
                    self.apply(a, v);
                } else {
                    self.late = Some((a, v, n - 1));
                }
            }
            self.dot += 1;
            if self.ly < 144 {
                if self.wy == self.ly && self.lcdc & 0x20 != 0 {
                    // The window starts on the line where WY equals LY, not on any
                    // line past WY: moving WY above LY mid-frame does not show it.
                    self.wy_hit = true;
                }
                if self.dot == 80 {
                    self.mode = 3;
                    self.mode3_end = 456; // until the pipeline's end is in sight
                    self.start_line();
                }
                // The pixels run on their own clock: the last few leave a little
                // after the CPU already reads mode 0.
                if self.dot >= 80 {
                    self.draw_dot();
                }
                self.wx_changed = false;
                self.tile_sel_glitch = false;
                if self.mode == 3 && (self.line.done || self.line.pos.wrapping_sub(140) < 20) {
                    self.find_mode3_end();
                }
                if self.mode == 3 && self.dot >= self.mode3_end {
                    self.mode = 0;
                    self.hblank = true;
                }
            }
            if self.dot == 456 {
                self.dot = 0;
                self.first_line = false;
                self.ly += 1;
                if self.ly == 144 {
                    self.mode = 1;
                    self.irq_vblank = true;
                    self.frames += 1;
                } else if self.ly == 154 {
                    self.ly = 0;
                    self.window_y = 0xFF;
                    self.wy_hit = false;
                    self.blank_frame = false;
                }
                if self.ly < 144 {
                    self.mode = 2;
                }
            }
            self.update_stat();
        }
    }

    /// Mode 3 begins: the sprites the OAM scan found, in fetch order, and an
    /// empty fetcher in front of 8 junk pixels.
    fn start_line(&mut self) {
        self.paint_pending();
        let mut sprites = [0u8; 10];
        let mut order = self.line_sprites();
        order.sort_by_key(|&s| (self.oam[s * 4 + 1], s));
        for (i, &s) in order.iter().enumerate() {
            sprites[i] = s as u8;
        }
        self.line = Line {
            bg_len: 8,
            pos: 240,
            startup: if self.cgb_hw { 6 } else { 8 },
            pal_prev: self.line.pal_prev,
            lcdc_prev: self.line.lcdc_prev,
            sprites,
            n_sprites: order.len() as u8,
            ..Default::default()
        };
    }

    /// The sprite X the next pixel's place matches (0 while the fine scroll is thrown away).
    fn obj_match_x(&self) -> u8 {
        let m = self.line.pos.wrapping_add(8);
        if m > 240 {
            0
        } else {
            m
        }
    }

    fn objects_on(&self) -> bool {
        self.lcdc & 0x02 != 0 || self.cgb_hw
    }

    /// Mode 3 ends a fixed few dots before the last pixel leaves (6 on the DMG,
    /// 4 on Game Boy Color hardware: as SameBoy has it, and as Mooneye's
    /// timings measure). Near the end of the line the pipeline is run ahead
    /// on a copy to see when that is; it is looked at again each dot, so a
    /// register written meanwhile still counts.
    fn find_mode3_end(&mut self) {
        let lead = if self.cgb_hw { 4 } else { 6 };
        let done = if self.line.done {
            Some(self.line.done_dot)
        } else {
            let (line, window_y, dot) = (self.line.clone(), self.window_y, self.dot);
            let mut found = None;
            for _ in 0..lead + 8 {
                self.dot += 1;
                self.draw_dot();
                if self.line.done {
                    found = Some(self.dot);
                    break;
                }
            }
            (self.line, self.window_y, self.dot) = (line, window_y, dot);
            found
        };
        if let Some(d) = done {
            // The fine scroll's dots count as whole M-cycles (Mooneye's
            // hblank_ly_scx_timing and intr_2_mode0_scx*), and a line the
            // window started on ends 3 dots later still (Gambatte's
            // window/arg late_wy tests).
            let scx = (self.scx & 7) as u32;
            let win = if self.line.window_started { 3 } else { 0 };
            self.mode3_end = if self.double_speed {
                // In double speed STAT reads mode 0 a dot after the last pixel,
                // the fine scroll unrounded (Gambatte's *_ds tests).
                d + 1 + win
            } else {
                d - lead + (4 - scx % 4) % 4 + win
            };
        }
    }

    /// One dot of mode 3.
    fn draw_dot(&mut self) {
        if self.line.pending.is_some() {
            self.paint_pending();
        }
        let prev = self.line.pal_prev;
        self.line.pal_prev = [self.bgp, self.obp0, self.obp1];
        self.line.pal_now = prev;
        self.line.lcdc_now = self.line.lcdc_prev;
        self.line.lcdc_prev = self.lcdc;
        if self.line.done {
            return;
        }
        self.draw_dot_inner();
    }

    fn draw_dot_inner(&mut self) {
        if self.line.startup > 0 {
            self.line.startup -= 1;
            return;
        }
        if self.line.obj_phase > 0 {
            self.obj_dot();
            return;
        }
        self.window_check();
        let l = &self.line;
        if self.wx == l.pos.wrapping_add(7)
            && (!self.cgb_hw || self.wx == 0)
            && l.window
            && !l.window_fetching
            && l.state == 0
            && l.bg_pos == 0
            && l.bg_len == 8
        {
            self.line.insert_px = true;
        }
        // Sprites at the next place: once the fetcher has its tile (and the queue
        // pixels), the sprite's row is fetched in 6 dots.
        let m = self.obj_match_x();
        while self.line.next_sprite < self.line.n_sprites
            && self.sprite_x(self.line.next_sprite) < m
        {
            self.line.next_sprite += 1;
        }
        if self.line.next_sprite < self.line.n_sprites
            && self.sprite_x(self.line.next_sprite) == m
            && self.objects_on()
        {
            self.line.during_obj = true;
            if self.line.state < 5 || self.line.bg_pos == self.line.bg_len {
                self.fetch_dot();
            } else {
                self.line.obj_phase = 1;
                self.obj_dot();
            }
            return;
        }
        self.line.during_obj = false;
        self.render_pixel();
        self.fetch_dot();
        if self.line.pos == 160 {
            self.line.done = true;
            self.line.done_dot = self.dot;
        }
    }

    fn sprite_x(&self, i: u8) -> u8 {
        self.oam[self.line.sprites[i as usize] as usize * 4 + 1]
    }

    /// Starts the window when the next place is at WX - 7.
    fn window_check(&mut self) {
        if self.line.window || !self.wy_hit || self.lcdc & 0x20 == 0 {
            return;
        }
        let (pos, wx) = (self.line.pos, self.wx);
        let cgb = self.cgb_hw;
        let start = if wx == 0 {
            pos == 249 || (pos == 240 && self.scx & 7 != 0) || (241..=248).contains(&pos)
        } else if (wx as u32) < 166 + cgb as u32 {
            if wx == pos.wrapping_add(7) {
                true
            } else if !cgb && wx == pos.wrapping_add(6) && !self.wx_changed {
                // The DMG's LCD and PPU fall out of step by a pixel.
                self.line.lx = self.line.lx.saturating_sub(1);
                true
            } else {
                false
            }
        } else {
            false
        };
        if start {
            self.line.window_started = true;
            self.window_y = self.window_y.wrapping_add(1);
            self.line.window_tile_x = 0;
            self.line.bg_pos = 0;
            self.line.bg_len = 0;
            self.line.window = true;
            self.line.window_fetching = true;
            self.line.state = 0;
            if wx == 0 && self.scx & 7 != 0 {
                self.line.startup = 1; // the fetcher stalls a dot here
            }
        }
    }

    /// One dot of a sprite fetch: the OAM entry at dot 2, the row's low byte at
    /// dot 4 and its high byte at dot 6, when the row joins the sprite queue.
    fn obj_dot(&mut self) {
        let phase = self.line.obj_phase;
        let s = self.line.sprites[self.line.next_sprite as usize] as usize;
        match phase {
            1 => self.fetch_dot(),
            2 => {
                self.fetch_dot();
                self.line.obj_tile = self.oam[s * 4 + 2];
                self.line.obj_flags = self.oam[s * 4 + 3];
            }
            4 => {
                let a = self.obj_row_addr(s);
                self.line.obj_lo = self.vram[a];
            }
            6 => {
                self.line.during_obj = false;
                let a = self.obj_row_addr(s);
                let hi = self.vram[a + 1];
                self.merge_sprite(s, self.line.obj_lo, hi, a);
                self.line.next_sprite += 1;
                self.line.obj_phase = 0;
                return;
            }
            _ => {}
        }
        self.line.obj_phase += 1;
    }

    /// The VRAM index of sprite `s`'s row on this line, for the height LCDC asks for now.
    fn obj_row_addr(&self, s: usize) -> usize {
        let tall = self.lcdc & 0x04 != 0;
        let mask = if tall { 15 } else { 7 };
        let mut row = self.ly.wrapping_sub(self.oam[s * 4]).wrapping_add(16) & mask;
        if self.line.obj_flags & 0x40 != 0 {
            row ^= mask;
        }
        let tile = if tall {
            self.line.obj_tile & 0xFE
        } else {
            self.line.obj_tile
        };
        let bank = if self.cgb && self.line.obj_flags & 0x08 != 0 {
            0x2000
        } else {
            0
        };
        bank + tile as usize * 16 + row as usize * 2
    }

    /// Lays a sprite's row over the sprite queue: a pixel already there keeps its
    /// place unless it is transparent (or, by OAM order, the new sprite comes first).
    fn merge_sprite(&mut self, s: usize, lo: u8, hi: u8, a: usize) {
        let l = &mut self.line;
        while (l.spr_len as usize) < 8 {
            l.spr[l.spr_len as usize] = Px::default();
            l.spr_len += 1;
        }
        let flags = l.obj_flags;
        let by_index = self.opri & 1 == 0;
        for i in 0..8u8 {
            let col = if flags & 0x20 != 0 { 7 - i } else { i };
            let bit = 7 - col;
            let c = ((lo >> bit) & 1) | (((hi >> bit) & 1) << 1);
            let t = &mut l.spr[i as usize];
            if c != 0 && (t.c == 0 || (by_index && t.sprite > s as u8)) {
                let row = ((a % 0x2000) % 16 / 2) as u8;
                *t = Px {
                    c,
                    attr: flags,
                    sprite: s as u8,
                    origin: Origin {
                        layer: 2,
                        tile: l.obj_tile,
                        tile_addr: 0x8000 + ((a % 0x2000) & !15) as u16,
                        row,
                        col,
                        sprite: s as u8,
                        color: c,
                        palette: if self.cgb {
                            flags & 7
                        } else {
                            (flags >> 4) & 1
                        },
                        bank: (a >= 0x2000) as u8,
                    },
                };
            }
        }
    }

    /// The fetcher's row: the window's line, or the background's under the scroll.
    fn fetcher_y(&self) -> u8 {
        if self.line.window {
            self.window_y
        } else {
            self.ly.wrapping_add(self.scy)
        }
    }

    /// The VRAM index of the fetcher's tile row, for the tile data area LCDC asks for now.
    fn bg_data_addr(&mut self) -> usize {
        let (tile, attr) = (self.line.tile, self.line.attr);
        self.line.last_tileset = self.lcdc & 0x10 != 0;
        let y = self.fetcher_y();
        let base = if self.lcdc & 0x10 != 0 {
            tile as usize * 16
        } else {
            (0x1000 + (tile as i8 as i32) * 16) as usize
        };
        let row = if attr & 0x40 != 0 { 7 - (y & 7) } else { y & 7 };
        self.line.row = row;
        self.line.tile_addr = 0x8000 + base as u16;
        let bank = if attr & 0x08 != 0 { 0x2000 } else { 0 };
        bank + base + row as usize * 2
    }

    /// One dot of the background (or window) fetcher.
    fn fetch_dot(&mut self) {
        match self.line.state {
            0 => {
                if self.lcdc & 0x20 == 0 {
                    self.line.window = false;
                }
                let map = if self.line.window {
                    if self.lcdc & 0x40 != 0 {
                        0x1C00
                    } else {
                        0x1800
                    }
                } else if self.lcdc & 0x08 != 0 {
                    0x1C00
                } else {
                    0x1800
                };
                let y = self.fetcher_y();
                let x = if self.line.window {
                    self.line.window_tile_x
                } else if self.line.pos.wrapping_add(16) < 8 {
                    self.scx >> 3
                } else {
                    let adjust = (self.cgb_hw && !self.line.during_obj) as u8;
                    (self
                        .scx
                        .wrapping_add(self.line.pos)
                        .wrapping_add(8)
                        .wrapping_sub(adjust)
                        / 8)
                        & 31
                };
                self.line.map_addr = map + x as usize + (y as usize / 8) * 32;
            }
            1 => {
                let a = self.line.map_addr;
                self.line.tile = self.vram[a];
                self.line.attr = if self.cgb { self.vram[0x2000 + a] } else { 0 };
            }
            2 | 4 => self.line.data_addr = self.bg_data_addr(),
            3 => {
                let a = self.line.data_addr;
                self.line.lo = self.glitch_read(a);
            }
            5 => {
                let a = self.line.data_addr + 1;
                self.line.hi = self.glitch_read(a);
                if self.line.window {
                    self.line.window_tile_x = (self.line.window_tile_x + 1) & 31;
                }
                self.line.state = 6;
                self.push_row();
                return;
            }
            _ => {
                self.push_row();
                return;
            }
        }
        self.line.state += 1;
    }

    /// A tile data read, mixed up while TILE_SEL has just been cleared on the
    /// Game Boy Color (Mealybug's tile_sel tests; SameBoy's model).
    fn glitch_read(&mut self, a: usize) -> u8 {
        let l = &mut self.line;
        if !self.tile_sel_glitch {
            let v = self.vram[a];
            l.sel_data = v;
            return v;
        }
        if l.last_tileset {
            l.sel_data = self.vram[a];
            if l.tile & 0x80 == 0 {
                l.tile
            } else {
                self.vram[a]
            }
        } else {
            l.sel_data
        }
    }

    /// Fills the background queue with the fetched row, once the queue is empty.
    fn push_row(&mut self) {
        if self.line.bg_pos < self.line.bg_len {
            return;
        }
        if self.wy_hit && self.lcdc & 0x20 == 0 && !self.cgb_hw && !self.line.no_push_glitch {
            // The DMG with the window off pushes a lone empty pixel where WX matches.
            let mut logical = self.line.pos.wrapping_add(7);
            if logical > 167 {
                logical = 0;
            }
            if self.wx == logical {
                self.line.bg[0] = Px::default();
                self.line.bg_pos = 0;
                self.line.bg_len = 1;
                return;
            }
        }
        let l = &mut self.line;
        for i in 0..8u8 {
            let col = if l.attr & 0x20 != 0 { 7 - i } else { i };
            let bit = 7 - col;
            let c = ((l.lo >> bit) & 1) | (((l.hi >> bit) & 1) << 1);
            l.bg[i as usize] = Px {
                c,
                attr: l.attr,
                sprite: 0,
                origin: Origin {
                    layer: l.window as u8,
                    tile: l.tile,
                    tile_addr: l.tile_addr,
                    row: l.row,
                    col,
                    sprite: 0,
                    color: c,
                    palette: l.attr & 7,
                    bank: (l.attr >> 3) & 1,
                },
            };
        }
        l.bg_pos = 0;
        l.bg_len = 8;
        l.state = 0;
    }

    /// Takes the next pixel from the queues: thrown away before place 0 (the
    /// junk and the fine scroll), else drawn.
    fn render_pixel(&mut self) {
        let l = &self.line;
        if l.next_sprite < l.n_sprites && self.sprite_x(l.next_sprite) == 0 && self.objects_on() {
            return; // nothing moves while a sprite at X = 0 waits
        }
        if l.bg_pos == l.bg_len {
            return;
        }
        let bg = if std::mem::take(&mut self.line.insert_px) {
            Px::default()
        } else {
            self.line.bg_pos += 1;
            self.line.bg[self.line.bg_pos as usize - 1]
        };
        let spr = if self.line.spr_len > 0 {
            let p = self.line.spr[0];
            self.line.spr.copy_within(1.., 0);
            self.line.spr_len -= 1;
            Some(p)
        } else {
            None
        };
        let p = self.line.pos;
        if p.wrapping_add(16) < 8 {
            // The fine scroll is used up (and, as SameBoy has it, a window
            // being fetched with SCX & 7 = 7 ends it a pixel early).
            if p & 7 == self.scx & 7
                || (self.line.window_fetching && p & 7 == 6 && self.scx & 7 == 7)
            {
                self.line.pos = 248;
            } else if p == 247 {
                self.line.pos = 240;
                return;
            }
        }
        self.line.window_fetching = false;
        if self.line.pos >= 160 {
            self.line.pos = self.line.pos.wrapping_add(1);
            return;
        }
        self.line.pos += 1;
        self.output(bg, spr);
    }

    /// Puts a pixel on the LCD: the background's, or the sprite's over it.
    fn output(&mut self, bg: Px, spr: Option<Px>) {
        let x = self.line.lx as usize;
        self.line.lx += 1;
        if x >= LCD_W {
            return;
        }
        let cgb = self.cgb;
        let mut bg_prio = cgb && bg.attr & 0x80 != 0;
        let lcdc = if self.cgb_hw {
            self.lcdc
        } else {
            self.line.lcdc_now
        };
        let spr = spr.filter(|s| s.c != 0 && lcdc & 0x02 != 0);
        if let Some(s) = spr {
            bg_prio |= s.attr & 0x80 != 0;
        }
        let mut bg_on = true;
        let bg_en = lcdc & 0x01 != 0;
        if !bg_en {
            if cgb {
                bg_prio = false; // sprites are always on top
            } else {
                bg_on = false; // the DMG blanks the background and window
            }
        }
        let c = if bg_on { bg.c } else { 0 };
        let px = match spr.filter(|_| !(c != 0 && bg_prio)) {
            Some(s) => Px {
                c: s.c,
                attr: s.attr,
                sprite: 1,
                origin: s.origin,
            },
            None => Px {
                c,
                attr: bg.attr,
                sprite: 0,
                origin: if bg_on {
                    bg.origin
                } else {
                    Origin {
                        layer: 3,
                        ..Default::default()
                    }
                },
            },
        };
        let i = self.ly as usize * LCD_W + x;
        if self.cgb_hw {
            // The Game Boy Color looks the colour up a dot later.
            self.paint_pending();
            self.line.pending = Some((i as u16, px));
        } else {
            let old = self.line.pal_now;
            let pal = [old[0] | self.bgp, old[1] | self.obp0, old[2] | self.obp1];
            self.paint(i, px, pal);
        }
    }

    /// Colours the pixel the Game Boy Color left a dot ago, with the palettes as they are now.
    fn paint_pending(&mut self) {
        if let Some((i, px)) = self.line.pending.take() {
            self.paint(i as usize, px, [self.bgp, self.obp0, self.obp1]);
        }
    }

    /// Writes pixel `i`: `px.sprite` is 1 for a sprite's pixel, 0 for the background's.
    fn paint(&mut self, i: usize, px: Px, pal: [u8; 3]) {
        let shade = |pal: u8, c: u8| (pal >> (c * 2)) & 3;
        let (mut f, mut rgb) = match (self.cgb, px.sprite) {
            (true, 0) => (px.c, Self::color(&self.bg_pal, px.attr & 7, px.c)),
            (true, _) => (px.c, Self::color(&self.ob_pal, px.attr & 7, px.c)),
            (false, 0) => {
                let f = shade(pal[0], px.c);
                (f, self.dmg_rgb(0, f))
            }
            (false, _) => {
                let o = (px.attr >> 4) & 1;
                let f = shade(pal[1 + o as usize], px.c);
                (f, self.dmg_rgb(1 + o, f))
            }
        };
        if self.blank_frame {
            // The LCD shows nothing until its first frame is done (little-things firstwhite).
            (f, rgb) = (0, 0x7FFF);
        }
        self.frame[i] = f;
        self.rgb[i] = rgb;
        if let Some(o) = self.origin.get_mut(i) {
            *o = px.origin;
        }
    }
}
