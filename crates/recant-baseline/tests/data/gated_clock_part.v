 DFFHQNx1_ASAP7_75t_R _16212_ (.CLK(clknet_2_0__leaf__08872_),
    .D(mem_la_addr[2]),
    .QN(_01928_));
 BUFx16f_ASAP7_75t_R clkbuf_2_0__f__08872_ (.A(clknet_0__08872_),
    .Y(clknet_2_0__leaf__08872_));
 BUFx16f_ASAP7_75t_R clkbuf_0__08872_ (.A(_08872_),
    .Y(clknet_0__08872_));
 ICGx1_ASAP7_75t_R _16178_ (.ENA(_00402_),
    .GCLK(_08872_),
    .SE(trace_valid),
    .CLK(clknet_leaf_10_clk));
 BUFx24_ASAP7_75t_R clkbuf_leaf_10_clk (.A(delaynet_2_clk),
    .Y(clknet_leaf_10_clk));
 BUFx16f_ASAP7_75t_R delaybuf_2_clk (.A(clknet_1_1__leaf_clk),
    .Y(delaynet_2_clk));
 BUFx16f_ASAP7_75t_R clkbuf_1_1__f_clk (.A(clknet_0_clk),
    .Y(clknet_1_1__leaf_clk));
 BUFx16f_ASAP7_75t_R clkbuf_0_clk (.A(clk),
    .Y(clknet_0_clk));
 DFFHQNx1_ASAP7_75t_R _17272_ (.CLK(clknet_leaf_7_clk_regs),
    .D(_00034_),
    .QN(_01930_));
 BUFx24_ASAP7_75t_R clkbuf_leaf_7_clk_regs (.A(clknet_1_1__leaf_clk_regs),
    .Y(clknet_leaf_7_clk_regs));
 BUFx16f_ASAP7_75t_R clkbuf_1_1__f_clk_regs (.A(clknet_0_clk_regs),
    .Y(clknet_1_1__leaf_clk_regs));
 BUFx16f_ASAP7_75t_R clkbuf_0_clk_regs (.A(clk_regs),
    .Y(clknet_0_clk_regs));
 BUFx16f_ASAP7_75t_R clkbuf_regs_0_clk (.A(delaynet_16_clk),
    .Y(clk_regs));
 BUFx16f_ASAP7_75t_R delaybuf_16_clk (.A(delaynet_15_clk),
    .Y(delaynet_16_clk));
 BUFx16f_ASAP7_75t_R delaybuf_15_clk (.A(delaynet_14_clk),
    .Y(delaynet_15_clk));
 BUFx16f_ASAP7_75t_R delaybuf_14_clk (.A(delaynet_13_clk),
    .Y(delaynet_14_clk));
 BUFx16f_ASAP7_75t_R delaybuf_13_clk (.A(clk),
    .Y(delaynet_13_clk));
