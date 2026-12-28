#pragma once

#include <algorithm>
#include <cmath>
#include <stdexcept>

struct Axis {
    int i;
    double value[4], slope[4];

    Axis(double x, int n, double scale) {
        if (!std::isfinite(x) || x < 1.0 || x > n - 2.0)
            throw std::domain_error("voltage outside BSIM table");
        i = std::min(int(x), n - 3) - 1;
        double u = x - (i + 1), v = 1 - u;
        value[0] = -.5*u*v*v;
        value[1] = 1.0 - u*u*(2.5 - 1.5*u);
        value[2] = .5*u*(1.0 + u*(4.0 - 3.0*u));
        value[3] = -.5*u*u*v;
        slope[0] = scale * v * (1.5*u - .5);
        slope[1] = scale * u * (4.5*u - 5.0);
        slope[2] = scale * (.5 + u*(4.0 - 4.5*u));
        slope[3] = scale * u * (1.5*u - 1.0);
    }
};

struct Device {
    double f[4] = {};
    double jac[3][4] = {};
};

struct Tables {
    const double *samples;
    int n;
    double low, scale;

    Device sample(int model, double vg, double vd, double vs, double sign) const {
        Axis g((sign*vg-low)*scale, n, scale);
        Axis d((sign*vd-low)*scale, n, scale);
        Axis s((sign*vs-low)*scale, n, scale);
        const double *base = samples + (((model*n+s.i)*n+g.i)*n+d.i)*4;
        Device out;
        for (int z = 0; z < 4; ++z) {
            double plane[4] = {}, dg[4] = {}, dd[4] = {};
            for (int y = 0; y < 4; ++y) {
                const double *p = base + (z*n+y)*n*4;
                for (int k = 0; k < 4; ++k) {
                    double row = d.value[0]*p[k] + d.value[1]*p[k+4]
                               + d.value[2]*p[k+8] + d.value[3]*p[k+12];
                    double dr = d.slope[0]*p[k] + d.slope[1]*p[k+4]
                              + d.slope[2]*p[k+8] + d.slope[3]*p[k+12];
                    plane[k] += g.value[y]*row;
                    dg[k] += g.slope[y]*row;
                    dd[k] += g.value[y]*dr;
                }
            }
            for (int k = 0; k < 4; ++k) {
                out.f[k] += s.value[z]*plane[k];
                out.jac[0][k] += s.value[z]*dg[k];
                out.jac[1][k] += s.value[z]*dd[k];
                out.jac[2][k] += s.slope[z]*plane[k];
            }
        }
        double conductance = std::exp(out.f[0]);
        out.f[0] = conductance*(vd-vs);
        for (int j = 0; j < 3; ++j) {
            out.f[j+1] *= sign;
            out.jac[j][0] *= sign*out.f[0];
        }
        out.jac[1][0] += conductance;
        out.jac[2][0] -= conductance;
        return out;
    }
};
