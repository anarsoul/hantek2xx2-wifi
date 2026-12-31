// Case for the bridge: an ESP32-S3 SuperMini with a LiPo cell beside it.
//
// Seen from above with the USB port on the left, from the front to the back:
// the board, a lane for the connector and the wires, the cell.
// With the large cell there is no lane: the connector lies behind the board, away from the antenna,
// and the board stands on legs, so that it is as close to the lid as in the small case.
// Its bulge points to the board, and its end with the wires away from the USB port.
// The origin is the inner corner at the floor, next to the USB port and the pad TX.
// Millimetres. "check" marks what was only estimated from photos;
// a board, a cell and a connector fit with these numbers, but check yours.

part = "all"; // [all, base, lid, base_print, lid_print, clash_base, clash_lid, clash_parts]
battery = "small"; // [small, large]
large = battery == "large";

/* [Board: published numbers, compared with a photo] */
pcb_l = 23.5;
pcb_w = 18;
pcb_t = 1.25;
usb_w = 9;
usb_h = 3.2;
usb_out = 1.4;          // how far the USB port sticks out over the edge
button_x = 8.75;        // from the edge with the USB port
button_y = 4.5;         // from the nearest long edge
led_x = 18;
led_y = 3.5;            // from the edge with the pad GND
bat_led_x = 1.1;        // the LED of the charger, "BAT"
bat_led_y = 3;
button_h = 2;           // check: top of a button over the board
glue_h = 2;             // measured: the drop of glue below the board
glue_d = 10;

/* [Cell and connector] */
// The small cell was measured; its label says 603040. The large one is a pack of 1200 mAh for RC cars,
// with the size that its seller gives.
bat_l = large ? 70.5 : 44;
bat_w = large ? 22.75 : 21.1;
bat_t = large ? 18.5 : 6.2;
bat_swell = large ? 0.5 : 1;    // room for the cell to swell; check for the large one
// The connector, plugged together: check. With the glue for the small cell, an SM-2P for the large one.
con_l = large ? 36 : 15;
con_w = large ? 10 : 8.5;
con_t = large ? 8 : 7.5;

/* [Plug of the USB cable] */
plug_w = 12.6;          // check
plug_h = 7.2;           // check

/* [Case] */
wall = 2;
floor_t = 1.6;
lid_t = 1.6;
radius = 3;             // outer corners
gap = 0.3;              // around the board
fit = 0.2;              // between the lid and the base
usb_skin = 0.8;         // wall left around the USB port
led_skin = 0.4;         // plastic left over the LEDs; 0 for holes
reset_gap = 0.7;        // between the pin of the lid and RESET: it must not be held down
snap = 0.4;             // how far the snaps reach into the wall

/* [Hidden] */
$fn = 32;
e = 0.01;
rib = 1.2;

lip = 4;                          // depth of the snaps of the lid
hook_lip = 2;                     // the same above the cell
over = 5.45;                      // top of the board to the lid, with the large cell
in_h = large ? max(bat_t + bat_swell + hook_lip, con_t + 0.5)
    : max(glue_h + 0.5 + pcb_t + usb_h + 1.6, bat_t + bat_swell + hook_lip, con_t + 0.5);
under = large ? in_h - over - pcb_t : glue_h + 0.5;     // floor to the bottom of the board
edge = 1;                         // wall to the edge of the board, for the wires that go round it
pcb_x = edge;
pcb_y = gap;
pcb_top = under + pcb_t;
usb_y = pcb_y + pcb_w / 2;
usb_z = pcb_top + usb_h / 2;
lane_y = pcb_y + pcb_w + gap + rib;
lane_w = con_w + 0.5;
bat_y = large ? lane_y : lane_y + lane_w + rib;
wire_end = 5.5;                   // the large cell: longer than it by this, for the wires at its end
in_l = max(bat_l + (large ? wire_end : 2.5), pcb_x + pcb_l + 6);
in_w = bat_y + bat_w + 1;
hook_x = [in_l * 0.25, in_l * 0.75];
boot = [pcb_x + button_x, pcb_y + button_y];
reset = [pcb_x + button_x, pcb_y + pcb_w - button_y];
led = [pcb_x + led_x, pcb_y + pcb_w - led_y];
bat_led = [pcb_x + bat_led_x, pcb_y + pcb_w - bat_led_y];

echo(outer = [in_l + 2 * wall, in_w + 2 * wall, in_h + floor_t + lid_t]);

module box(p, s) translate(p) cube(s);

module slab(z, h, grow = wall) {
    r = max(radius - wall + grow, 0.5);
    translate([0, 0, z]) linear_extrude(h)
        offset(r) offset(delta = grow - r) square([in_l, in_w]);
}

// A slot with round ends along x.
module slot(x0, x1, y, w, z, h) hull() for (x = [x0 + w / 2, x1 - w / 2])
    translate([x, y, z]) cylinder(d = w, h = h);

// Room for the plug, from the outside down to the skin round the port.
module plug() translate([-wall - e, usb_y, usb_z]) rotate([90, 0, 90])
    linear_extrude(wall - usb_skin + e) offset(1.5) square([plug_w - 3, plug_h - 3], center = true);

// ---- The snaps: [centre, length, turn, depth] of each. The turn points y at the wall.
snaps = large ? [
    [[34, 0], 9, 180, lip],
    [[in_l - 10.5, 0], 9, 180, lip],
    [[in_l, usb_y], 9, -90, lip],
    [[0, bat_y + bat_w / 2], 9, 90, hook_lip],
    [[in_l, bat_y + bat_w / 2], 9, -90, hook_lip],
    [[hook_x[0], in_w], 8, 0, hook_lip],
    [[hook_x[1], in_w], 8, 0, hook_lip],
] : [
    [[pcb_x + pcb_l + (in_l - pcb_x - pcb_l) / 2 + 0.5, 0], 9, 180, lip],
    [[0, lane_y + lane_w / 2], 7, 90, lip],
    [[in_l, lane_y + lane_w / 2], 7, -90, lip],
    [[hook_x[0], in_w], 8, 0, hook_lip],
    [[hook_x[1], in_w], 8, 0, hook_lip],
];

module at_snap(s) translate([s[0][0], s[0][1], in_h]) rotate(s[2]) children();

// The ridge, or with g the groove for it.
module ridge(s, g = 0) translate([0, 0, -s[3] + 0.9])
    rotate([90, 0, 90]) linear_extrude(s[1] + (g > 0 ? 1 : 0), center = true)
        polygon([[-fit - e, -0.8 - g], [snap + g, -0.2 - g], [snap + g, 0.2 + g], [-fit - e, 0.8 + g]]);

module base() {
    difference() {
        slab(-floor_t, floor_t + in_h);
        slab(0, in_h + 1, 0);
        plug();
        // The USB port, open to the top so that the board can be put in from above.
        box([-wall - e, usb_y - usb_w / 2 - 0.25, usb_z - usb_h / 2 - 0.25],
            [wall + 2 * e, usb_w + 0.5, in_h]);
        for (s = snaps) at_snap(s) ridge(s, 0.15);
        // Air from below, and a notch to lift the lid with a screwdriver.
        for (y = [4.5 : 3.2 : 15]) slot(pcb_x + 2, pcb_x + pcb_l - 2, pcb_y + y, 1.6, -floor_t - 1, floor_t + 2);
        box([in_l - 13.5, -wall - e, in_h - 1], [6, 1.2, 2]);
    }
    // What the board lies on. The wires cross its edge near the pad GND.
    box([pcb_x, -e, -e], [3, gap + 1.4, under]);
    box([pcb_x + 11, -e, -e], [pcb_l - 11, gap + 1.4, under]);
    box([-e, pcb_y + pcb_w - 1, -e], [pcb_x + 1.4, 1 + gap + rib, under]);
    box([pcb_x + 11, pcb_y + pcb_w - 1.4, -e], [pcb_l - 11, 1.4 + gap + rib, under]);
    // The side of the board, and stops behind it that leave out the antenna.
    box([pcb_x + 11, pcb_y + pcb_w + gap, -e], [pcb_l - 11 + gap + 1.6, rib, pcb_top + 1]);
    box([pcb_x + pcb_l + gap, -e, -e], [1.6, 3.8, pcb_top + 1]);
    box([pcb_x + pcb_l + gap, pcb_y + pcb_w + gap - 3.5, -e], [1.6, 3.6, pcb_top + 1]);
    // Between the connector and the cell, open at both ends for the wires.
    for (x = [large ? 32 : 7, in_l - 7 - 11]) box([x, bat_y - rib, -e], [11, rib, large ? 11 : bat_t - 1]);
    // Keeps the large cell off its wires.
    if (large) box([bat_l + 1, in_w - 9, -e], [1.5, 9 + e, 9]);
}

module lid() {
    difference() {
        union() {
            slab(in_h, lid_t);
            for (s = snaps) at_snap(s) {
                box([-s[1] / 2, -fit - 1.2, -s[3]], [s[1], 1.2, s[3] + e]);
                ridge(s);
            }
            // Closes the slot over the USB port.
            box([-usb_skin, usb_y - usb_w / 2, usb_z + usb_h / 2 + 0.25],
                [usb_skin, usb_w, in_h - usb_z - usb_h / 2]);
            // Hold the board down at the pads.
            for (x = [pcb_x + 3.2, pcb_x + pcb_l - 3], y = [pcb_y + 0.1, pcb_y + pcb_w - 1.4])
                box([x, y, pcb_top + 0.2], [1.8, 1.3, in_h - pcb_top]);
            // Wide pads over the cell, with room for it to swell.
            for (x = [large ? 20 : 9, in_l - 15]) box([x, bat_y + 3, bat_t + bat_swell], [6, bat_w - 6, in_h - bat_t - bat_swell + e]);
            // Leads a paper clip to BOOT.
            translate([boot[0], boot[1], pcb_top + button_h + 0.6])
                cylinder(d = 4, h = in_h - pcb_top - button_h - 0.6 + e);
        }
        plug();
        translate([boot[0], boot[1], 0]) cylinder(d = 2, h = in_h + lid_t + 1);
        for (p = [led, bat_led]) translate([p[0], p[1], in_h - e])
            cylinder(d = p == led ? 4 : 3, h = led_skin > 0 ? lid_t - led_skin + e : lid_t + 1);
        // The tongue over RESET: a slit round it, and thinner than the lid.
        // It reaches over the lane, since the window of the LED is beside it.
        translate([0, 0, in_h - e]) linear_extrude(lid_t + 1) difference() {
            tongue(0.6);
            tongue(0);
            translate([reset[0] - 10, reset[1] + 12.5]) square([20, 5]);
        }
        translate([0, 0, in_h - e]) linear_extrude(0.6) tongue(0);
        // Air over the chip and behind the board.
        for (y = [4.9, 7.7, 10.5]) slot(pcb_x + 13.5, pcb_x + pcb_l + 1, y, 1.6, in_h - e, lid_t + 1);
        for (y = [5 : 2.8 : 17]) slot(pcb_x + pcb_l + 3.5, large ? 46 : in_l - 2.5, y, 1.6, in_h - e, lid_t + 1);
    }
    translate([reset[0], reset[1], pcb_top + button_h + reset_gap])
        cylinder(d = 2.4, h = in_h + 0.7 - pcb_top - button_h - reset_gap);
}

module tongue(g) offset(g) translate([reset[0] - 2.2, reset[1] - 2.5]) square([4.4, 15.5]);

// ---- What goes inside, to look at and to check against.
module board() {
    color("#222") box([pcb_x, pcb_y, under], [pcb_l, pcb_w, pcb_t]);
    color("silver") box([pcb_x - usb_out, usb_y - usb_w / 2, pcb_top], [7.5, usb_w, usb_h]);
    color("gray") for (p = [boot, reset]) translate([p[0], p[1], pcb_top]) {
        translate([-1.2, -2, 0]) cube([2.4, 4, button_h - 0.4]);
        cylinder(d = 1.6, h = button_h);
    }
    color("white") translate([led[0] - 1, led[1] - 1, pcb_top]) cube([2, 2, 1]);
    color("red") box([pcb_x + pcb_l - 2, pcb_y + 4.3, pcb_top], [2.1, 6.2, 1]);
    color("#def") translate([pcb_x + glue_d / 2 + 0.3, usb_y + 1, under - glue_h]) cylinder(d = glue_d, h = glue_h);
}
module cell() color("lightgray") box([large ? 0.5 : (in_l - bat_l) / 2, bat_y + 0.5, 0.02], [bat_l, bat_w, bat_t + bat_swell - 0.04]);
module connector() color("ivory") box(large ? [in_l - con_l - 1, 4, 0.02] : [in_l / 2 - con_l / 2, lane_y + 0.25, 0.02], [con_l, con_w, con_t]);
module contents() { board(); cell(); connector(); }

if (part == "all") {
    base();
    contents();
    translate([0, 0, in_h + 12.8]) lid();
}
if (part == "base") base();
if (part == "lid") lid();
if (part == "base_print") translate([0, 0, floor_t]) base();
if (part == "lid_print") translate([0, in_w, in_h + lid_t]) rotate([180, 0, 0]) lid();
if (part == "clash_base") intersection() { base(); translate([0, 0, 0.01]) contents(); }
if (part == "clash_lid") intersection() { lid(); contents(); }
if (part == "clash_parts") intersection() { base(); translate([0, 0, 0.01]) lid(); }
