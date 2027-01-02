
kernel void photo(device const float *source [[buffer(0)]],
                  device float *output [[buffer(1)]],
                  constant Settings &params [[buffer(2)]],
                  constant Profile &profile [[buffer(3)]],
                  uint index [[thread_position_in_grid]]) {
    develop(source, output, params, profile, index);
}
