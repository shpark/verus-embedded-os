// The PMP of Hazard3 alone, with the parameters of the RP2350 (datasheet 3.8.3, 3.8.8.1).
module top(input clk, input rst_n, input [11:0] cfg_addr, input cfg_wen, input [31:0] cfg_wdata,
           output [31:0] cfg_rdata, input [31:0] addr, input wide, input write,
           output fetch_denied, output data_denied);
hazard3_pmp #(
    .U_MODE(1), .PMP_REGIONS(11), .PMP_GRAIN(3), .PMP_HARDWIRED(11'h700),
    .PMP_HARDWIRED_ADDR({32'h35ffffff, 32'h13ffffff, 32'h01ffffff, {8{32'h0}}}),
    .PMP_HARDWIRED_CFG({8'h1f, 8'h1f, 8'h1f, {8{8'h0}}}), .EXTENSION_XH3PMPM(1)
) pmp (
    .clk(clk), .rst_n(rst_n), .cfg_addr(cfg_addr), .cfg_wen(cfg_wen), .cfg_wdata(cfg_wdata), .cfg_rdata(cfg_rdata),
    .i_addr(addr), .i_instr_is_32bit(wide), .i_m_mode(1'b0), .i_kill(fetch_denied),
    .d_addr(addr), .d_m_mode(1'b0), .d_write(write), .d_kill(data_denied));
endmodule
