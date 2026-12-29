#include "lut.hpp"
#include <vector>

using Vector = std::vector<double>;

struct Stepper {
    int nodes, first, copies;
    Tables tables;
    const int *mos;
    const double *caps, *resistance, *tank;
    int nf, nc;
    Vector charge, current, jac, residual, terminals;
    double loss[3];

    Stepper(const int *shape, const double *grid, const double *samples, const int *f,
            const double *c, const double *r, const double *t)
        : nodes(shape[0]), first(shape[1] ? 4 : 12), copies(shape[2]),
          tables{samples, shape[3], grid[0], 1/grid[1]}, mos(f), caps(c),
          resistance(r), tank(t), nf(shape[4]), nc(shape[5]),
          charge(nodes), current(nodes), jac(nodes*nodes), residual(nodes),
          terminals(3*nf) {}

    double &at(int i, int j) {
        return jac[i*nodes+j];
    }

    void devices(const double *v, double a) {
        std::fill_n(loss, 3, 0.);
        std::fill(charge.begin(), charge.end(), 0);
        std::fill(current.begin(), current.end(), 0);
        std::fill(jac.begin(), jac.end(), 0);
        for (int k = 0; k < nf; ++k) {
            const int *b = mos + 5*k;
            int body = b[3];
            Device m = tables.sample(b[4], v[b[0]]-v[body], v[b[1]]-v[body],
                                     v[b[2]]-v[body], body ? -1 : 1);
            double drop = v[b[1]] - v[b[2]];
            double bias = body ? std::max(v[b[1]],v[b[2]])-v[b[0]]
                               : v[b[0]]-std::min(v[b[1]],v[b[2]]);
            int category = bias < .1*v[1] ? 1 : (std::abs(drop) > .1*v[1] ? 2 : 0);
            loss[category] += m.f[0]*drop;
            current[b[1]] += m.f[0];
            current[b[2]] -= m.f[0];
            for (int i = 0; i < 3; ++i) {
                terminals[3*k+i] = m.f[i+1];
                charge[b[i]] += m.f[i+1];
                charge[body] -= m.f[i+1];
                for (int j = 0; j < 3; ++j)
                    at(b[i], b[j]) += a*m.jac[j][i+1];
                at(b[1], b[i]) += m.jac[i][0];
                at(b[2], b[i]) -= m.jac[i][0];
            }
        }
        for (int k = 0; k < nc; ++k) {
            int i = int(caps[3*k]), j = int(caps[3*k+1]);
            double c = caps[3*k+2], q = c*(v[i]-v[j]);
            charge[i] += q;
            charge[j] -= q;
            at(i,i) += a*c;
            at(j,j) += a*c;
            at(i,j) -= a*c;
            at(j,i) -= a*c;
        }
    }

    void record_power(double *power, const double *v, double dt,
                      const Vector &prev_q, const Vector &older_q) const {
        power[0] = v[1]*residual[1]+v[2]*residual[2]+v[3]*residual[3];
        std::copy_n(loss, 3, power+1);
        double mos_work = 0, cap_work = 0;
        for (int k = 0; k < nf; ++k) {
            const int *b = mos + 5*k;
            for (int j = 0; j < 3; ++j) {
                int i = 3*k+j;
                double dq = 1.5*terminals[i] - 2*prev_q[i] + .5*older_q[i];
                mos_work += (v[b[j]] - v[b[3]]) * dq;
            }
        }
        for (int k = 0; k < nc; ++k) {
            int i = int(caps[3*k]), j = int(caps[3*k+1]);
            double drop = v[i]-v[j], prev = v[i-nodes]-v[j-nodes];
            double older = v[i-2*nodes]-v[j-2*nodes];
            cap_work += caps[3*k+2]*drop*(1.5*drop - 2*prev + .5*older);
        }
        power[4] = mos_work/dt;
        power[5] = cap_work/dt;
    }

    void network(const double *v, double a) {
        for (int k = 0; k < 4; ++k) {
            int p = 4+k, y = 8+k, s = 12+k, prev = 8+(k+3)%4;
            double g = 1/resistance[k];
            current[s] += (v[s]-v[p])*g/copies;
            at(s,s) += g/copies;
            at(s,p) -= g/copies;
            if (first == 12) continue;
            double c = tank[0], l = tank[1], z = tank[2], loss = tank[3];
            double gain = tank[4], lock = tank[5], amp = tank[6];
            double x = v[p]-v[1]/2, u = v[y], h = gain/(amp*amp);
            double gm = loss + gain - h*(x*x+u*u);
            double drive = gm*x + lock*(v[prev]-x);
            charge[p] = c*v[p];
            charge[y] = l*u/z;
            current[p] = (u-drive)/z + (v[p]-v[s])*g;
            current[y] = loss*u - x;
            at(p,p) = a*c + g - (gm - 2*h*x*x - lock)/z;
            at(p,s) = -g;
            at(p,y) = (1+2*h*x*u)/z;
            at(p,prev) = -lock/z;
            at(y,p) = -1;
            at(y,y) = a*l/z + loss;
        }
    }

    double solve() {
        for (int k = nodes-1; k >= first; --k) {
            if (!(std::abs(at(k,k)) > 1e-21)) throw std::runtime_error("singular");
            double inv = 1/at(k,k);
            for (int i = first; i < k; ++i) {
                if (at(i,k) == 0) continue;
                double f = at(i,k)*inv;
                residual[i] -= f*residual[k];
                for (int j = first; j < k; ++j)
                    at(i,j) -= f*at(k,j);
            }
        }
        double norm = 0;
        for (int i = first; i < nodes; ++i) {
            double d = residual[i];
            for (int j = first; j < i; ++j) d -= at(i,j)*residual[j];
            d /= at(i,i);
            if (!std::isfinite(d)) throw std::runtime_error("nonfinite");
            residual[i] = d;
            norm = std::max(norm, std::abs(d));
        }
        return norm;
    }

    int march(int steps, double dt, double *trace, double *supply, int &total) {
        Vector older(nodes), last(nodes);
        Vector older_q(3*nf), prev_q(3*nf);
        for (int k = 0; k < 2; ++k) {
            const double *v = trace + k*nodes;
            devices(v, 0);
            network(v, 0);
            (k == 0 ? older : last) = charge;
            (k == 0 ? older_q : prev_q) = terminals;
        }
        const double a = 1.5/dt;
        for (int k = 2; k < steps+2; ++k) {
            double *v = trace + k*nodes;
            for (int i = first; i < nodes; ++i)
                v[i] = v[i-nodes]+std::clamp(v[i-nodes]-v[i-2*nodes], -.08, .08);
            for (int iter = 0; ; ++iter) {
                if (iter >= 30) return k;
                ++total;
                devices(v, a);
                network(v, a);
                for (int i = 0; i < nodes; ++i)
                    residual[i] = current[i] + (.5*older[i]-2*last[i]+1.5*charge[i])/dt;
                double norm = solve();
                if (norm < 2e-8) break;
                double damp = std::min(1., .18/norm);
                for (int i = first; i < nodes; ++i) v[i] -= damp*residual[i];
            }
            record_power(supply+6*(k-2), v, dt, prev_q, older_q);
            older_q.swap(prev_q);
            prev_q.swap(terminals);
            older.swap(last);
            last.swap(charge);
        }
        return 0;
    }
};

extern "C" int march(const int *shape, const double *grid, const double *samples,
                     const int *mos, const double *caps, const double *resistance,
                     const double *tank, double dt, double *trace, double *supply, int *total) {
    try {
        Stepper solver(shape, grid, samples, mos, caps, resistance, tank);
        return solver.march(shape[6], dt, trace, supply, *total);
    } catch (const std::domain_error &) {
        return -1;
    } catch (const std::exception &) {
        return -2;
    }
}
