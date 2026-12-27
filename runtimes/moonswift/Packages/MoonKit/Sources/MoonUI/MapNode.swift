import MapKit
import MoonKit
import SwiftUI

/// `ui.map`, on the system's own map: its pins, the routes between them, and
/// the camera, which frames them all unless the view says where to look.
/// Moonframe's `provider` and `key` choose a tile service there; here the map
/// is always the system's.
struct MapNode: View {
    let node: Node
    let send: (LuauValue) -> Void

    @Environment(\.accessibilityReduceMotion) private var still
    @State private var camera: MapCameraPosition = .automatic

    private struct Pin: Identifiable {
        let id: Int
        let place: CLLocationCoordinate2D
        let label: String
        let selected: Bool
        let message: LuauValue?
    }

    private struct Route: Identifiable {
        let id: Int
        let places: [CLLocationCoordinate2D]
    }

    /// What moves the camera: the user may drag it until this changes.
    private struct Aim: Equatable {
        let center: LuauValue?
        let zoom: Double?
        let places: [Double]
    }

    var body: some View {
        let pins = pins, routes = routes
        Map(position: $camera) {
            ForEach(routes) { route in
                MapPolyline(coordinates: route.places).stroke(.tint, lineWidth: 4)
            }
            ForEach(pins) { pin in
                Annotation(pin.label, coordinate: pin.place) { mark(pin) }
                    .annotationTitles(.hidden)
            }
        }
        .frame(
            width: node.number("width").map { CGFloat($0) },
            height: node.number("height").map { CGFloat($0) }
        )
        .onChange(of: aim, initial: true) { old, new in
            let next = position(new)
            if node.flag("glide"), !still, old != new { withAnimation { camera = next } } else { camera = next }
        }
    }

    private func mark(_ pin: Pin) -> some View {
        Button {
            if let message = pin.message { send(message) }
        } label: {
            Text(pin.label)
                .font(.footnote.bold())
                .foregroundStyle(.white)
                .frame(width: 28, height: 28)
                .background(.tint, in: .circle)
                .overlay(Circle().strokeBorder(.white, lineWidth: 2))
                .scaleEffect(pin.selected ? 1.25 : 1)
                // A finger needs more than the mark's own size.
                .frame(width: 44, height: 44)
                .contentShape(.circle)
        }
        .buttonStyle(.plain)
        .disabled(pin.message == nil)
        .accessibilityLabel("Pin \(pin.label)")
        .accessibilityAddTraits(pin.selected ? .isSelected : [])
    }

    private var pins: [Pin] {
        node.props["pins"].items.enumerated().compactMap { index, pin in
            guard let place = Self.place(pin["lat"]?.number, pin["lon"]?.number) else { return nil }
            return Pin(
                id: index, place: place, label: pin["label"]?.string ?? "",
                selected: pin["selected"]?.bool ?? false, message: pin["msg"]
            )
        }
    }

    /// A route's `via` or `path` is one flat list: lat, lon, lat, lon.
    private var routes: [Route] {
        node.props["routes"].items.enumerated().compactMap { index, route in
            let flat = (route["via"] ?? route["path"]).items.compactMap(\.number)
            let places = stride(from: 0, to: flat.count - 1, by: 2).compactMap { Self.place(flat[$0], flat[$0 + 1]) }
            return places.count > 1 ? Route(id: index, places: places) : nil
        }
    }

    private var aim: Aim {
        Aim(
            center: node.props["center"], zoom: node.number("zoom"),
            places: pins.flatMap { [$0.place.latitude, $0.place.longitude] }
        )
    }

    private func position(_ aim: Aim) -> MapCameraPosition {
        let center = aim.center.items.compactMap(\.number)
        guard center.count == 2, let place = Self.place(center[0], center[1]) else { return .automatic }
        // Each zoom level shows half the degrees of the one before.
        let span = 360 / pow(2, min(max(aim.zoom ?? 11, 1), 20))
        return .region(MKCoordinateRegion(center: place, span: MKCoordinateSpan(latitudeDelta: span, longitudeDelta: span)))
    }

    /// Nil for what no map has: MapKit raises on some of it.
    private static func place(_ lat: Double?, _ lon: Double?) -> CLLocationCoordinate2D? {
        guard let lat, let lon, abs(lat) <= 90, abs(lon) <= 180 else { return nil }
        return CLLocationCoordinate2D(latitude: lat, longitude: lon)
    }
}

private extension LuauValue? {
    var items: [LuauValue] {
        guard case .table(let array, _)? = self else { return [] }
        return array
    }
}
